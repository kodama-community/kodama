// Copyright (c) 2025 Kodama Project. All rights reserved.
// Released under the GPL-3.0 license as described in the file LICENSE.
// Authors: Kokic (@kokic)

use std::{
    io::Write,
    sync::mpsc::RecvTimeoutError,
    time::{Duration, Instant},
};

use camino::{Utf8Path, Utf8PathBuf};
use eyre::WrapErr;
use notify::{Config, RecommendedWatcher, Watcher};

use crate::cli::output::{stderrln, stdout_line, with_stdout};

use super::strategy::{
    display_watch_path, fold_watch_change_lines, missing_path_level, should_handle_watch_event,
    watch_mode_for_path, MissingPathLevel, WatchBatcher, WatchChangeFoldState,
};

const WATCH_DEBOUNCE: Duration = Duration::from_millis(250);

/// from: https://github.com/notify-rs/notify/blob/main/examples/monitor_raw.rs#L18
pub(in crate::cli::serve) fn watch_paths<P: AsRef<Utf8Path>, F, R>(
    watched_paths: &[P],
    assets_dir: &Utf8Path,
    quiet: bool,
    ready: R,
    mut action: F,
) -> eyre::Result<()>
where
    F: FnMut(&[Utf8PathBuf]) -> eyre::Result<()>,
    R: FnOnce() -> eyre::Result<()>,
{
    let explicit_paths: Vec<_> = watched_paths
        .iter()
        .map(|path| {
            let path = path.as_ref();
            path.canonicalize_utf8().unwrap_or_else(|_| path.to_owned())
        })
        .collect();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut batcher = WatchBatcher::new(WATCH_DEBOUNCE);
    let mut fold_state = WatchChangeFoldState::default();

    // Automatically select the best implementation for your platform.
    // You can also access each implementation directly e.g. INotifyWatcher.
    let mut watcher = RecommendedWatcher::new(tx, Config::default())?;

    // All files and directories at that path and
    // below will be monitored for changes.

    if !quiet {
        with_stdout(|mut stdout| stdout.write_all(b"[watch] "))?;
    }
    for watched_path in watched_paths {
        let watched_path = watched_path.as_ref();
        if !watched_path.exists() {
            let watched_path_display = display_watch_path(watched_path);
            match missing_path_level(watched_path, assets_dir) {
                MissingPathLevel::Hint => {
                    stderrln!(
                        "<dim>[watch] Hint: Optional path \"{}\" does not exist, skipping.</>",
                        watched_path_display
                    );
                }
                MissingPathLevel::Warning => {
                    stderrln!(
                        "<y>[watch] Warning: Path \"{}\" does not exist, skipping.</>",
                        watched_path_display
                    );
                }
            }
            continue;
        }

        let mode = watch_mode_for_path(watched_path);
        watcher
            .watch(watched_path.as_std_path(), mode)
            .wrap_err_with(|| format!("failed to watch `{watched_path}`"))?;
        if !quiet {
            with_stdout(|mut stdout| write!(stdout, "\"{}\"  ", display_watch_path(watched_path)))?;
        }
    }
    if !quiet {
        stdout_line(format_args!("\n\nPress Ctrl+C to stop watching.\n"))?;
    }

    ready()?;

    loop {
        let now = Instant::now();
        let res = match batcher.time_until_ready(now) {
            Some(wait) => rx.recv_timeout(wait),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };

        match res {
            Ok(Ok(event)) => {
                // Generally, we only need to listen for changes in file content `ModifyKind::Data(_)`,
                // but since notify-rs always only gets `Modify(Any)` on Windows,
                // we expand the listening scope here.
                if let Some(paths) = collect_event_paths(event, &explicit_paths) {
                    batcher.push_paths(paths, Instant::now());
                }

                while let Ok(Ok(event)) = rx.try_recv() {
                    if let Some(paths) = collect_event_paths(event, &explicit_paths) {
                        batcher.push_paths(paths, Instant::now());
                    }
                }
                while let Ok(Err(error)) = rx.try_recv() {
                    stderrln!("<r>[watch] Error: {:?}</>", error);
                }
            }
            Ok(Err(error)) => {
                stderrln!("<r>[watch] Error: {:?}</>", error);
            }
            Err(RecvTimeoutError::Timeout) => {
                let Some(changed_paths) = batcher.take_ready(Instant::now()) else {
                    continue;
                };
                process_batch(&changed_paths, &mut fold_state, quiet, &mut action)?;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    Ok(())
}

fn process_batch<F>(
    changed_paths: &[Utf8PathBuf],
    fold_state: &mut WatchChangeFoldState,
    quiet: bool,
    action: &mut F,
) -> eyre::Result<()>
where
    F: FnMut(&[Utf8PathBuf]) -> eyre::Result<()>,
{
    if !quiet {
        with_stdout(|mut stdout| {
            for line in fold_watch_change_lines(fold_state, changed_paths) {
                writeln!(stdout, "{line}")?;
            }
            stdout.flush()
        })?;
    }
    if let Err(err) = action(changed_paths) {
        // Rebuild failures during user editing are acceptable, but retain the cause chain.
        stderrln!("<y>[watch] Rebuild failed: {:#}</>", err);
    }
    Ok(())
}

fn collect_event_paths(
    event: notify::Event,
    explicit_paths: &[Utf8PathBuf],
) -> Option<Vec<Utf8PathBuf>> {
    if !should_handle_watch_event(&event.kind) {
        return None;
    }
    Some(
        event
            .paths
            .iter()
            .filter_map(|path| Utf8PathBuf::from_path_buf(path.clone()).ok())
            .filter(|path| {
                if crate::environment::is_free() {
                    let root = crate::environment::root_dir();
                    let Ok(relative) = path.strip_prefix(&root) else {
                        return false;
                    };
                    if super::analysis::is_temp_like_path(path)
                        || path.is_dir()
                        || relative
                            .components()
                            .any(|part| part.as_str().starts_with('.'))
                        || matches!(
                            relative.as_str(),
                            "kodama.reload" | "kodama.json" | "kodama.graph.json"
                        )
                        || (path.extension() == Some("svg") && path.with_extension("typ").is_file())
                    {
                        return false;
                    }
                }
                !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("html"))
                    || explicit_paths.contains(path)
            })
            .collect::<Vec<_>>(),
    )
}
