//! The window's stylesheet uses only design tokens (ui/check_tokens.py, DESIGN.md), and the page
//! the server embeds carries the design gallery.

use std::path::Path;
use std::process::Command;

#[test]
fn the_window_uses_only_design_tokens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = match Command::new("python3").arg(root.join("ui/check_tokens.py")).output() {
        Ok(out) => out,
        Err(err) => return eprintln!("skipped: python3 is not available ({err})"),
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

#[test]
fn the_gallery_is_drawn_by_the_window_itself() {
    let html = glint_server::INDEX_HTML;
    assert!(html.contains(r#"if (location.pathname === "/gallery") gallery();"#));
    assert!(html.contains(r#":root[data-theme="dark"]"#), "dark tokens are keyed to data-theme");
}
