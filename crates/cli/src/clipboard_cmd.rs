//! `hermes clipboard image` — write this machine's clipboard image to a file.
//!
//! Ports upstream `hermes_cli/clipboard_cmd.py` and the Linux slice of
//! `hermes_cli/clipboard.py`: Wayland (`wl-paste`) then X11 (`xclip`), with atomic writes and
//! upstream's exit codes (0 written, 1 no image, 3 no tool, 4 write failed). macOS, Windows/WSL
//! PowerShell extraction and non-PNG normalization remain gaps.

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use serde_json::{Value, json};

const EXIT_OK: i32 = 0;
const EXIT_NO_IMAGE: i32 = 1;
const EXIT_NO_TOOL: i32 = 3;
const EXIT_WRITE_FAILED: i32 = 4;

const WAYLAND_MIME_PREFERENCE: [&str; 5] = [
    "image/png",
    "image/jpeg",
    "image/bmp",
    "image/gif",
    "image/webp",
];

fn find_tool(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// Image MIME type by magic bytes; PNG is what the extractor prefers, but a copied image file is
/// written byte for byte.
fn mime(head: &[u8]) -> &'static str {
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return "image/webp";
    }
    const SIGNATURES: [(&[u8], &str); 6] = [
        (b"\x89PNG\r\n\x1a\n", "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"GIF8", "image/gif"),
        (b"BM", "image/bmp"),
        (b"II*\x00", "image/tiff"),
        (b"MM\x00*", "image/tiff"),
    ];
    SIGNATURES
        .iter()
        .find(|(signature, _)| head.starts_with(signature))
        .map_or("application/octet-stream", |(_, mime)| mime)
}

fn wayland_extract() -> Option<(String, Vec<u8>)> {
    let types = Command::new("wl-paste")
        .args(["--list-types"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !types.status.success() {
        return None;
    }
    let listing = String::from_utf8_lossy(&types.stdout);
    let mime = WAYLAND_MIME_PREFERENCE
        .iter()
        .find(|mime| listing.lines().any(|line| line.trim() == **mime))?;
    let output = Command::new("wl-paste")
        .args(["--type", mime])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    Some(((*mime).to_owned(), output.stdout))
}

fn xclip_extract() -> Option<(String, Vec<u8>)> {
    let targets = Command::new("xclip")
        .args(["-selection", "clipboard", "-t", "TARGETS", "-o"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !targets.status.success() {
        return None;
    }
    if !String::from_utf8_lossy(&targets.stdout)
        .lines()
        .any(|line| line.trim() == "image/png")
    {
        return None;
    }
    let output = Command::new("xclip")
        .args(["-selection", "clipboard", "-t", "image/png", "-o"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    Some(("image/png".to_owned(), output.stdout))
}

fn enabled_tools() -> Vec<&'static str> {
    let mut tools = Vec::new();
    if env::var_os("WAYLAND_DISPLAY").is_some() {
        tools.push("wl-paste");
    }
    tools.push("xclip");
    tools
}

fn write_image(dest: &Path, data: &[u8]) -> Result<Value> {
    let parent = dest
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    if dest.is_dir() {
        anyhow::bail!("{} is a directory", dest.display());
    }
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("create a temporary file in {}", parent.display()))?;
    temporary
        .write_all(data)
        .with_context(|| format!("write {}", dest.display()))?;
    temporary
        .persist(dest)
        .with_context(|| format!("replace {}", dest.display()))?;
    Ok(json!({
        "ok": true,
        "path": dest.display().to_string(),
        "mime": mime(&data[..data.len().min(16)]),
        "bytes": data.len(),
    }))
}

/// Write the clipboard image to `out`; returns upstream's exit code.
pub fn image(out: &Path, as_json: bool) -> Result<i32> {
    let dest = out.canonicalize().unwrap_or_else(|_| out.to_path_buf());
    let tools = enabled_tools();
    let mut tool_found = false;

    if env::var_os("WAYLAND_DISPLAY").is_some() && find_tool("wl-paste").is_some() {
        tool_found = true;
        if let Some((_, data)) = wayland_extract() {
            return report(write_image(&dest, &data), as_json);
        }
    }
    if find_tool("xclip").is_some() {
        tool_found = true;
        if let Some((_, data)) = xclip_extract() {
            return report(write_image(&dest, &data), as_json);
        }
    }

    if !tool_found {
        let message = format!(
            "no clipboard tool found; install one of: {}",
            tools.join(", ")
        );
        let reply = json!({
            "ok": false,
            "reason": "no_tool",
            "tools": tools,
            "message": message,
        });
        if as_json {
            println!("{reply}");
        } else {
            eprintln!("{message}");
        }
        return Ok(EXIT_NO_TOOL);
    }

    let reply =
        json!({"ok": false, "reason": "no_image", "message": "the clipboard holds no image"});
    if as_json {
        println!("{reply}");
    } else {
        eprintln!("the clipboard holds no image");
    }
    Ok(EXIT_NO_IMAGE)
}

fn report(result: Result<Value>, as_json: bool) -> Result<i32> {
    match result {
        Ok(reply) => {
            if as_json {
                println!("{reply}");
            } else {
                println!(
                    "{}",
                    reply
                        .get("path")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                );
            }
            Ok(EXIT_OK)
        }
        Err(error) => {
            let reply = json!({
                "ok": false,
                "reason": "write_failed",
                "message": format!("cannot write: {error:#}"),
            });
            if as_json {
                println!("{reply}");
            } else {
                eprintln!("{}", reply["message"].as_str().unwrap_or_default());
            }
            Ok(EXIT_WRITE_FAILED)
        }
    }
}
