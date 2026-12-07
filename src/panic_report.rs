// Copyright (c) 2025 Kodama Project. All rights reserved.
// Released under the GPL-3.0 license as described in the file LICENSE.

use std::{
    backtrace::{Backtrace, BacktraceStatus},
    cell::RefCell,
    io::{self, Write},
    panic::{self, PanicHookInfo},
    path::{Path, PathBuf},
};

thread_local! {
    static SOURCE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Attach the current input file to an unexpected failure. This is not used
/// for ordinary input errors, which carry their own precise source position.
pub(crate) fn with_source<T>(path: &Path, f: impl FnOnce() -> T) -> T {
    struct RestoreSource(Option<PathBuf>);
    impl Drop for RestoreSource {
        fn drop(&mut self) {
            SOURCE.with(|source| source.replace(self.0.take()));
        }
    }

    let _restore = RestoreSource(SOURCE.with(|source| source.replace(Some(path.to_owned()))));
    f()
}

/// Last-resort diagnostics for bugs, not a recovery mechanism. The CLI exits
/// immediately after unwinding instead of continuing the build with partial state.
pub(crate) fn install() {
    panic::set_hook(Box::new(report));
}

fn report(info: &PanicHookInfo<'_>) {
    let message = info
        .payload()
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown panic payload");
    let source = SOURCE.try_with(|slot| slot.try_borrow().ok().and_then(|path| path.clone()));
    let mut out = io::stderr().lock();
    let _ = write!(out, "Error: internal Kodama error");
    if let Ok(Some(path)) = source {
        let _ = write!(out, " while parsing {}", path.display());
    }
    let _ = writeln!(out, ": {message}");
    if let Some(location) = info.location() {
        let _ = writeln!(out, "  Implementation location: {location}");
    }
    let backtrace = Backtrace::capture();
    if backtrace.status() == BacktraceStatus::Captured {
        let _ = writeln!(out, "{backtrace}");
    } else {
        let _ = writeln!(out, "  Set RUST_BACKTRACE=1 for a stack trace.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_context_is_restored_after_unwinding() {
        let path = Path::new("trees/index.md");
        with_source(path, || {
            let failure = panic::catch_unwind(|| {
                with_source(Path::new("trees/inner.md"), || panic!("test panic"));
            });
            assert!(failure.is_err());
            SOURCE.with(|source| assert_eq!(source.borrow().as_deref(), Some(path)));
        });
        SOURCE.with(|source| assert_eq!(*source.borrow(), None));
    }
}
