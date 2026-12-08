//! `hermes skills opt-out|opt-in` — the `.no-bundled-skills` marker.
//!
//! Ports the marker half of `hermes_cli/skills_hub.py::{do_opt_out,do_opt_in}`. Removing pristine
//! bundled skills and re-seeding them remain gaps because the port does not track bundled installs.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

const MARKER: &str = ".no-bundled-skills";

fn marker(profile: &Path) -> PathBuf {
    profile.join(MARKER)
}

/// Write the opt-out marker; existing skills stay on disk.
pub fn opt_out(profile: &Path, remove: bool) -> Result<()> {
    let path = marker(profile);
    fs::write(
        &path,
        "This profile opted out of bundled-skill seeding (`hermes skills opt-out`).\nDelete this file to re-enable sync on the next `hermes update`.\n",
    )
    .with_context(|| format!("write {}", path.display()))?;
    println!("Opted out of bundled-skill seeding.");
    println!("Marker: {}", path.display());
    if remove {
        println!(
            "Note: removing pristine bundled skills is not ported; existing skills were left in place."
        );
    } else {
        println!("Existing skills on disk were left in place.");
    }
    Ok(())
}

/// Remove the opt-out marker so bundled-skill seeding may resume.
pub fn opt_in(profile: &Path, sync: bool) -> Result<()> {
    let path = marker(profile);
    match fs::remove_file(&path) {
        Ok(()) => println!("Opt-out marker removed; bundled-skill seeding resumes."),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            println!("No opt-out marker present; bundled-skill seeding is already enabled.");
        }
        Err(error) => return Err(error).context("remove the opt-out marker"),
    }
    if sync {
        println!("Note: re-seeding bundled skills is not ported.");
    }
    Ok(())
}
