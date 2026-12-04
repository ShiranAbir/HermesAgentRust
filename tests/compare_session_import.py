"""Compare text-only Python SQLite session import with its pinned schema."""

import argparse
import hashlib
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import warnings

UPSTREAM = "403e21026342e4fb5856fee10926213e10b9e678"
SESSION = "20260103_040506_ab12cd"


def run(binary, state, profile, *arguments):
    return subprocess.run(
        [str(binary), "--state-dir", str(state), "--profile", profile, *arguments],
        text=True,
        capture_output=True,
        check=False,
    )


def create_python_snapshot(snapshot, live_db, upstream):
    sys.path.insert(0, str(upstream))
    import hermes_state

    with warnings.catch_warnings():
        warnings.simplefilter("ignore", DeprecationWarning)
        with hermes_state.SessionDB(db_path=live_db) as database:
            database.create_session(SESSION, "cli")
            database.append_message(SESSION, "user", "  question δ  ")
            database.append_message(SESSION, "assistant", "answer\nsecond line")
            database.append_message(SESSION, "user", "follow-up")
            database.append_message(SESSION, "assistant", "\0json:\"literal marker text\"")
            database.create_session("unsupported-session", "cli")
            database.append_message("unsupported-session", "tool", "tool output")
            database.create_session("multimodal-session", "cli")
            database.append_message("multimodal-session", "user", [{"type": "image"}])
            reference_rows = database.get_messages(SESSION)
            expected = [
                {"role": row["role"], "content": row["content"]}
                for row in reference_rows
            ]

    # Make the operator input a standalone SQLite backup, not a live Hermes store.
    source_connection = sqlite3.connect(live_db)
    snapshot_connection = sqlite3.connect(snapshot)
    source_connection.backup(snapshot_connection)
    snapshot_connection.execute("PRAGMA journal_mode=DELETE")
    snapshot_connection.close()
    source_connection.close()

    # Assert the full pinned schema was copied and the legacy rows carry these values.
    connection = sqlite3.connect(f"file:{snapshot}?mode=ro", uri=True)
    session_columns = {row[1] for row in connection.execute("PRAGMA table_info(sessions)")}
    message_columns = {row[1] for row in connection.execute("PRAGMA table_info(messages)")}
    if not {"id", "source", "started_at"} <= session_columns:
        raise AssertionError("Python fixture does not have the pinned sessions schema")
    if not {"id", "session_id", "role", "content", "timestamp", "tool_calls"} <= message_columns:
        raise AssertionError("Python fixture does not have the pinned messages schema")
    rows = connection.execute(
        "SELECT role, content FROM messages WHERE session_id = ? ORDER BY id", (SESSION,)
    ).fetchall()
    connection.close()
    if [role for role, _content in rows] != [message["role"] for message in expected]:
        raise AssertionError("Python API and pinned SQLite message order disagree")
    return expected


def input_directory_state(path):
    entries = sorted(item.name for item in path.parent.iterdir())
    contents = {
        item.name: hashlib.sha256(item.read_bytes()).hexdigest()
        for item in path.parent.iterdir()
        if item.is_file()
    }
    return entries, contents


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    parser.add_argument("--workspace", required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    if subprocess.check_output(["git", "-C", str(upstream), "rev-parse", "HEAD"], text=True).strip() != UPSTREAM:
        raise AssertionError("upstream checkout is not the pinned Hermes revision")
    binary = args.rust_binary.resolve(strict=True)
    workspace = args.workspace.resolve()
    workspace.mkdir(parents=True, exist_ok=True)
    legacy_home = workspace / "legacy-python-home"
    legacy_home.mkdir(parents=True)
    live_db = legacy_home / "state.db"
    input_dir = workspace / "operator-snapshot"
    input_dir.mkdir()
    source = input_dir / "python-state.sqlite3"
    expected = create_python_snapshot(source, live_db, upstream)
    original_source_state = input_directory_state(source)
    if original_source_state[0] != [source.name]:
        raise AssertionError("Python backup is not a standalone SQLite snapshot")
    state = workspace / "rust-state"
    created = run(binary, state, "default", "profile", "create", "imported")
    if created.returncode != 0:
        raise AssertionError(f"profile creation failed: {created.stderr}")
    db = state / "profiles" / "imported" / "sessions.sqlite3"
    connection = sqlite3.connect(db)
    connection.executescript(
        """
        CREATE TABLE messages (
            sequence INTEGER PRIMARY KEY,
            session_id TEXT NOT NULL,
            payload TEXT NOT NULL
        );
        CREATE TRIGGER fail_final_message BEFORE INSERT ON messages
        WHEN NEW.payload LIKE '%answer%'
        BEGIN SELECT RAISE(ABORT, 'injected import failure'); END;
        """
    )
    connection.close()
    sidecar = Path(str(source) + "-wal")
    sidecar.write_bytes(b"active WAL marker")
    sidecar_state = input_directory_state(source)
    active_sidecar = run(
        binary, state, "imported", "import-session", "--source", source, "--session", SESSION
    )
    if active_sidecar.returncode == 0 or "sidecar exists" not in active_sidecar.stderr:
        raise AssertionError("active SQLite WAL sidecar was not refused")
    if input_directory_state(source) != sidecar_state:
        raise AssertionError("sidecar refusal changed source directory entries or bytes")
    sidecar.unlink()
    if input_directory_state(source) != original_source_state:
        raise AssertionError("removing the test sidecar did not restore source directory state")
    failed_commit = run(
        binary, state, "imported", "import-session", "--source", source, "--session", SESSION
    )
    if failed_commit.returncode == 0:
        raise AssertionError("injected destination write failure unexpectedly succeeded")
    connection = sqlite3.connect(db)
    partial = connection.execute(
        "SELECT COUNT(*) FROM messages WHERE session_id = ?", (SESSION,)
    ).fetchone()[0]
    connection.execute("DROP TRIGGER fail_final_message")
    connection.commit()
    connection.close()
    if partial != 0:
        raise AssertionError("failed transaction left a partial destination transcript")

    imported = run(binary, state, "imported", "import-session", "--source", source, "--session", SESSION)
    if imported.returncode != 0:
        raise AssertionError(f"import failed: {imported.stderr}")
    result = json.loads(imported.stdout)
    if result != {"success": True, "session_id": SESSION, "messages_imported": len(expected)}:
        raise AssertionError(f"unexpected import result: {result!r}")

    transcript = run(binary, state, "imported", "transcript", SESSION)
    if transcript.returncode != 0:
        raise AssertionError(f"transcript failed: {transcript.stderr}")
    actual = json.loads(transcript.stdout)
    if actual != expected:
        raise AssertionError(f"imported transcript differs from Python rows: {actual!r}")

    duplicate = run(binary, state, "imported", "import-session", "--source", source, "--session", SESSION)
    if duplicate.returncode == 0 or "session ID already exists" not in duplicate.stderr:
        raise AssertionError("duplicate destination was not refused")
    after_duplicate = run(binary, state, "imported", "transcript", SESSION)
    if after_duplicate.returncode != 0 or json.loads(after_duplicate.stdout) != expected:
        raise AssertionError("duplicate attempt changed the imported transcript")

    unsupported = run(
        binary, state, "imported", "import-session", "--source", source,
        "--session", "unsupported-session",
    )
    if unsupported.returncode == 0 or "only user and assistant text are supported" not in unsupported.stderr:
        raise AssertionError("unsupported tool message was not clearly refused")
    connection = sqlite3.connect(db)
    rows = connection.execute(
        "SELECT COUNT(*) FROM messages WHERE session_id = ?", ("unsupported-session",)
    ).fetchone()[0]
    connection.close()
    if rows != 0:
        raise AssertionError("failed import left a partial destination transcript")
    multimodal = run(
        binary, state, "imported", "import-session", "--source", source,
        "--session", "multimodal-session",
    )
    if multimodal.returncode == 0 or "structured content is outside this import slice" not in multimodal.stderr:
        raise AssertionError("structured multimodal content was not clearly refused")
    if input_directory_state(source) != original_source_state:
        raise AssertionError("source snapshot directory entries or bytes changed during import")
    print("Text-only import matches the pinned Python SQLite schema; ID/order/content, forced rollback, duplicate and sidecar refusal, unsupported role/content rejection, and unchanged source entries/bytes passed.")


if __name__ == "__main__":
    main()
