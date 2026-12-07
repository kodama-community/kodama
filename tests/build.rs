// Copyright (c) 2025 Kodama Project. All rights reserved.
// Released under the GPL-3.0 license as described in the file LICENSE.

mod common;

use common::Site;
use std::{
    fs,
    time::{Duration, SystemTime},
};

impl Site {
    fn mark_page(&self, slug: &str) -> SystemTime {
        let path = self.0.join(format!("publish/{slug}.html"));
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000))
            .unwrap();
        fs::metadata(path).unwrap().modified().unwrap()
    }
}

#[test]
fn markdown_only_builds_do_not_require_typst() {
    let site = Site::new();
    site.write("trees/index.md", "# Plain Markdown\n\nContent\n");
    for _ in 0..2 {
        let output = site.command(&["build"]).env("PATH", "").output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn unchanged_builds_preserve_page_modification_times() {
    let site = Site::new();
    site.write("trees/index.md", "# Root\n\n[](/child.md#:embed)\n");
    site.write("trees/child.md", "# Child\n\nContent\n");
    site.write("trees/other.md", "# Other\n\nUnrelated\n");
    site.build();

    let pages: Vec<_> = ["index", "child", "other"]
        .into_iter()
        .map(|slug| (slug, site.mark_page(slug)))
        .collect();
    for args in [vec!["build"], vec!["build", "--no-cache"]] {
        let output = site.run(&args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        for (slug, modified) in &pages {
            let path = site.0.join(format!("publish/{slug}.html"));
            assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), *modified);
        }
    }

    site.write("trees/other.md", "# Other\n\nUnrelated\n\n\n");
    site.build();
    for (slug, modified) in pages {
        let path = site.0.join(format!("publish/{slug}.html"));
        assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), modified);
    }
}

#[test]
fn changed_pages_and_embeds_update_without_rewriting_unrelated_pages() {
    let site = Site::new();
    site.write("trees/index.md", "# Root\n\n[](/child.md#:embed)\n");
    site.write("trees/child.md", "# Child\n\nBEFORECHANGE\n");
    site.write("trees/other.md", "# Other\n\nUnrelated\n");
    site.build();
    let pages: Vec<_> = ["index", "child", "other"]
        .into_iter()
        .map(|slug| (slug, site.mark_page(slug)))
        .collect();

    site.write("trees/child.md", "# Child\n\nAFTERCHANGE\n");
    site.build();
    for (slug, modified) in pages {
        let path = site.0.join(format!("publish/{slug}.html"));
        let updated = fs::metadata(&path).unwrap().modified().unwrap();
        if slug == "other" {
            assert_eq!(updated, modified);
        } else {
            assert_ne!(updated, modified);
            let html = fs::read_to_string(path).unwrap();
            assert!(html.contains("AFTERCHANGE"));
            assert!(!html.contains("BEFORECHANGE"));
        }
    }

    site.write("Kodama.toml", "[kodama]\nbase-url = \"/updated/\"\n");
    site.build();
    for slug in ["index", "child", "other"] {
        let path = site.0.join(format!("publish/{slug}.html"));
        assert!(fs::read_to_string(path)
            .unwrap()
            .contains("href=\"/updated/main.css\""));
    }
}

#[test]
fn missing_or_corrupted_pages_are_rebuilt_from_unchanged_sources() {
    let site = Site::new();
    site.write("trees/index.md", "# Root\n\nOriginal\n");
    site.build();
    let path = site.0.join("publish/index.html");
    let original = fs::read(&path).unwrap();

    fs::remove_file(&path).unwrap();
    site.build();
    assert_eq!(fs::read(&path).unwrap(), original);

    let mut corrupted = original.clone();
    corrupted[0] = b'?';
    fs::write(&path, corrupted).unwrap();
    site.build();
    assert_eq!(fs::read(&path).unwrap(), original);

    fs::write(&path, [0xff, 0xfe]).unwrap();
    site.build();
    assert_eq!(fs::read(&path).unwrap(), original);
}

fn stderr_of(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_invalid_emphasis(site: &Site, command: &str, path: &str, line: usize, column: usize) {
    let output = site.run(&[command]);
    let stderr = stderr_of(&output);
    assert_eq!(output.status.code(), Some(1), "{command}: {stderr}");
    assert!(!stderr.contains("panicked at"), "{command}: {stderr}");

    let expected = format!("{path}:{line}:{column}: invalid emphasis: unclosed delimiter \"_\"");
    assert!(
        stderr.replace('\\', "/").contains(&expected),
        "{command}: expected {expected:?} in stderr, got:\n{stderr}"
    );
}

#[test]
fn invalid_markdown_emphasis_fails_check_and_build_at_unicode_column() {
    let site = Site::new();
    let path = "trees/index.md";
    site.write(path, "# Root\r\n\r\n中文 😀 _unclosed\r\n");

    for command in ["check", "build"] {
        assert_invalid_emphasis(&site, command, path, 3, 6);
    }
}

#[test]
fn invalid_emphasis_in_metadata_uses_the_original_value_offset() {
    let site = Site::new();
    let path = "trees/index.md";
    site.write(
        path,
        "---\r\ntaxon: note\r\ntitle:   Note _unclosed  \r\n---\r\n\r\nBody.\r\n",
    );

    assert_invalid_emphasis(&site, "check", path, 3, 15);
}

#[test]
fn invalid_emphasis_in_nested_subtree_reports_the_source_file() {
    let site = Site::new();
    site.write("Kodama.toml", "[suffix]\nmarkdown = \"markdown\"\n");
    site.write("trees/index.markdown", "# Root\n\nContent.\n");
    let path = "trees/notes/source.markdown";
    site.write(
        path,
        concat!(
            "# Note\n\n",
            "<remark slug=\"outer\">\n",
            "Outer body.\n\n",
            "<proof slug=\"inner\">Inside _unclosed</proof>\n",
            "</remark>\n",
        ),
    );

    assert_invalid_emphasis(&site, "check", path, 6, 28);
}

#[test]
fn invalid_emphasis_after_a_subtree_reports_the_original_root_position() {
    let site = Site::new();
    let path = "trees/index.md";
    site.write(
        path,
        concat!(
            "# Root\n\n",
            "<remark slug=\"child\">\n",
            "First paragraph.\n\n",
            "Second paragraph.\n\n",
            "Third paragraph.\n",
            "</remark>\n\n",
            "After _unclosed\n",
        ),
    );

    assert_invalid_emphasis(&site, "check", path, 11, 7);
}

#[test]
fn free_builds_in_place() {
    let site = Site::new();
    fs::remove_file(site.0.join("Kodama.toml")).unwrap();
    site.write("README.md", "# Root\n\nContent\n");

    let output = site.run(&["build", "--free"]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    assert!(site.0.join("README.html").exists());
}

#[test]
fn free_ignores_an_existing_config_file() {
    let site = Site::new();
    site.write("Kodama.toml", "[build]\noutput = \"./custom\"\n");
    site.write("index.md", "# Root\n\nContent\n");

    let output = site.run(&["build", "--free"]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    assert!(site.0.join("index.html").exists());
    assert!(!site.0.join("custom").exists());
    assert!(
        stderr_of(&output).contains("Ignoring"),
        "{}",
        stderr_of(&output)
    );
}

#[test]
fn config_and_free_conflict() {
    let site = Site::new();

    let output = site.run(&["build", "--config", "Kodama.toml", "--free"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr_of(&output));
}
