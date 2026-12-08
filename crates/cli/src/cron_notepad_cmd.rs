//! `hermes cron notepad` — read and write a job's durable key/value scratchpad.
//!
//! Ports `cron/notepad.py` through `hermes_sqlite::CronNotepad`: list/get/set/delete with the
//! upstream size caps. Prompt injection of the notepad and profile-zone timestamps remain gaps.

use std::path::Path;

use anyhow::{Context, Result};
use clap::ValueEnum;
use hermes_sqlite::{CronNotepad, NotepadError};

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum NotepadAction {
    List,
    Get,
    Set,
    Delete,
}

fn adapter(error: NotepadError) -> anyhow::Error {
    anyhow::Error::new(error)
}

/// Run one notepad action. Returns false when a get/delete target was missing (exit code 1).
pub fn run(
    root: &Path,
    job_id: &str,
    action: NotepadAction,
    key: Option<&str>,
    value: Option<&str>,
) -> Result<bool> {
    if job_id.trim().is_empty() {
        anyhow::bail!("a job ID is required");
    }
    let notepad = CronNotepad::open(root).map_err(adapter)?;
    match action {
        NotepadAction::List => {
            let notes = notepad.list(job_id).map_err(adapter)?;
            if notes.is_empty() {
                println!("Notepad for job {job_id} is empty.");
            }
            for note in notes {
                println!(
                    "  {} = {}\n    updated: {}",
                    note.key, note.value, note.updated_at
                );
            }
            Ok(true)
        }
        NotepadAction::Set => {
            let key = key.context("set requires <key> and <value>")?;
            let value = value.context("set requires <key> and <value>")?;
            notepad.set(job_id, key, value).map_err(adapter)?;
            println!("Set notepad key '{key}' for job {job_id}.");
            Ok(true)
        }
        NotepadAction::Get => {
            let key = key.context("get requires <key>")?;
            match notepad.get(job_id, key).map_err(adapter)? {
                Some(value) => {
                    println!("{value}");
                    Ok(true)
                }
                None => {
                    println!("No notepad key '{key}' for job {job_id}.");
                    Ok(false)
                }
            }
        }
        NotepadAction::Delete => {
            let key = key.context("delete requires <key>")?;
            if notepad.delete(job_id, key).map_err(adapter)? {
                println!("Deleted notepad key '{key}' for job {job_id}.");
                Ok(true)
            } else {
                println!("No notepad key '{key}' for job {job_id}.");
                Ok(false)
            }
        }
    }
}
