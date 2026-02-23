#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env, fs, io,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NEW_CONSOLE: u32 = 0x00000010;

const TRASH_DIR_NAME: &str = ".trash";
const NO_REQUEST_TEXT: &str = "No user request found";
const MAX_GAP_MS: i64 = 25 * 60 * 1000;
const INTERRUPT_GAP_MS: i64 = 60 * 60 * 1000;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionActionRequest {
    action: String,
    cwd: Option<String>,
    session_id: Option<String>,
    rel_path: Option<String>,
    trash_rel_path: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionActionResponse {
    ok: bool,
    original_rel_path: Option<String>,
    trash_rel_path: Option<String>,
    trashed_at: Option<String>,
}

impl SessionActionResponse {
    fn success() -> Self {
        Self {
            ok: true,
            original_rel_path: None,
            trash_rel_path: None,
            trashed_at: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionMessage {
    role: String,
    text: String,
    timestamp: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionSummary {
    id: String,
    file_name: String,
    project_name: String,
    created_at: String,
    last_message_at: String,
    first_request: String,
    entry_count: usize,
    user_command_count: usize,
    session_id: String,
    cwd: String,
    active_ms: i64,
    active_duration: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionSummariesPayload {
    root_path: String,
    sessions: Vec<SessionSummary>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TrashSessionSummary {
    #[serde(flatten)]
    session: SessionSummary,
    trash_rel_path: String,
    original_rel_path: String,
    trashed_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TrashSessionSummariesPayload {
    root_path: String,
    sessions: Vec<TrashSessionSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionMessagesPayload {
    rel_path: String,
    messages: Vec<SessionMessage>,
}

fn normalize_env_value(raw: &str) -> String {
    raw.trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim()
        .to_string()
}

fn detect_home_dir() -> Option<PathBuf> {
    if let Some(home) = env::var_os("HOME") {
        return Some(PathBuf::from(home));
    }
    if let Some(home) = env::var_os("USERPROFILE") {
        return Some(PathBuf::from(home));
    }
    match (env::var_os("HOMEDRIVE"), env::var_os("HOMEPATH")) {
        (Some(drive), Some(home_path)) => Some(PathBuf::from(drive).join(home_path)),
        _ => None,
    }
}

fn default_sessions_root() -> Option<PathBuf> {
    detect_home_dir().map(|home| home.join(".codex").join("sessions"))
}

fn resolve_sessions_root() -> PathBuf {
    if let Ok(raw) = env::var("SESSIONS_ROOT_PATH") {
        let normalized = normalize_env_value(&raw);
        if !normalized.is_empty() {
            return PathBuf::from(normalized);
        }
    }

    if let Some(default_root) = default_sessions_root() {
        if default_root.exists() {
            return default_root;
        }
    }

    env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("sessions")
}

fn get_trash_root(root: &Path) -> PathBuf {
    root.join(TRASH_DIR_NAME)
}

fn is_windows_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/'))
        || value.starts_with("\\\\")
}

fn is_posix_path(value: &str) -> bool {
    value.starts_with('/')
}

fn quote_posix_arg(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

fn quote_powershell_arg(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn normalize_relative_jsonl_path(value: &str) -> Result<String, String> {
    let rel = value.replace('\\', "/").trim_start_matches('/').to_string();
    if rel.is_empty() || rel.contains('\0') || !rel.ends_with(".jsonl") {
        return Err("Invalid session path.".to_string());
    }

    for component in Path::new(&rel).components() {
        if matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err("Path is outside sessions root.".to_string());
        }
    }
    Ok(rel)
}

fn parse_trash_rel_path(value: &str) -> Result<(String, String), String> {
    let normalized = normalize_relative_jsonl_path(value)?;
    let prefix = format!("{TRASH_DIR_NAME}/");
    if !normalized.starts_with(&prefix) {
        return Err("Invalid trash session path.".to_string());
    }

    let rest = &normalized[prefix.len()..];
    let mut parts = rest.split('/').filter(|part| !part.is_empty());
    let _trash_id = parts
        .next()
        .ok_or_else(|| "Invalid trash session path.".to_string())?;
    let original_candidate = parts.collect::<Vec<_>>().join("/");
    if original_candidate.is_empty() {
        return Err("Invalid original session path.".to_string());
    }
    let original_rel_path = normalize_relative_jsonl_path(&original_candidate)?;
    if original_rel_path.starts_with(&prefix) {
        return Err("Invalid original session path.".to_string());
    }
    Ok((normalized, original_rel_path))
}

fn cleanup_empty_parents(start_dir: &Path, stop_dir: &Path) {
    let mut current = start_dir.to_path_buf();
    let stop = stop_dir.to_path_buf();
    while current.starts_with(&stop) && current != stop {
        let is_empty = match fs::read_dir(&current) {
            Ok(mut entries) => entries.next().is_none(),
            Err(_) => false,
        };
        if !is_empty {
            break;
        }
        if fs::remove_dir(&current).is_err() {
            break;
        }
        match current.parent() {
            Some(parent) => current = parent.to_path_buf(),
            None => break,
        }
    }
}

fn collect_jsonl_files(
    base: &Path,
    current: &Path,
    skip_trash_dir: bool,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    if !current.exists() {
        return Ok(());
    }

    let entries = fs::read_dir(current)
        .map_err(|err| format!("Failed to read directory {}: {err}", current.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("Failed to read directory entry: {err}"))?;
        let file_type = entry
            .file_type()
            .map_err(|err| format!("Failed to resolve file type: {err}"))?;
        let full = entry.path();

        if file_type.is_dir() {
            if skip_trash_dir && entry.file_name().to_string_lossy() == TRASH_DIR_NAME {
                continue;
            }
            collect_jsonl_files(base, &full, skip_trash_dir, out)?;
            continue;
        }

        if !file_type.is_file() {
            continue;
        }

        if full.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
            continue;
        }

        let rel = full
            .strip_prefix(base)
            .map_err(|err| format!("Failed to compute relative path: {err}"))?
            .to_string_lossy()
            .replace('\\', "/");

        out.push((rel, full));
    }

    Ok(())
}

fn system_time_to_rfc3339(value: SystemTime) -> String {
    let dt: DateTime<Utc> = value.into();
    dt.to_rfc3339()
}

fn parse_timestamp_millis(value: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|dt| dt.timestamp_millis())
}

fn format_duration(ms: i64) -> String {
    if ms < 1000 {
        return "0s".to_string();
    }
    let total_seconds = ms / 1000;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    let mut parts = Vec::new();
    if hours > 0 {
        parts.push(format!("{hours}h"));
    }
    if minutes > 0 {
        parts.push(format!("{minutes}m"));
    }
    if hours == 0 && minutes == 0 && seconds > 0 {
        parts.push(format!("{seconds}s"));
    }
    if parts.is_empty() {
        "0s".to_string()
    } else {
        parts.join(" ")
    }
}

fn for_each_json_block<F>(raw: &str, mut on_value: F)
where
    F: FnMut(Value),
{
    let mut buffer = String::new();
    let mut depth: i64 = 0;
    let mut in_string = false;
    let mut escaped = false;
    let mut started = false;

    for ch in raw.chars() {
        if !started {
            if ch.is_whitespace() {
                continue;
            }
            if ch != '{' {
                continue;
            }
            started = true;
        }

        buffer.push(ch);

        if in_string {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' {
                escaped = true;
                continue;
            }
            if ch == '"' {
                in_string = false;
            }
            continue;
        }

        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    if let Ok(value) = serde_json::from_str::<Value>(buffer.trim()) {
                        on_value(value);
                    }
                    buffer.clear();
                    started = false;
                }
            }
            _ => {}
        }
    }
}

fn extract_message_text(content: &[Value]) -> String {
    let mut parts = Vec::new();
    for piece in content {
        if let Some(text) = piece.get("text").and_then(Value::as_str) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_string());
            }
        }
    }
    if parts.is_empty() {
        "[no text]".to_string()
    } else {
        parts.join("\n\n")
    }
}

fn is_instruction_text(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.starts_with('<') && trimmed.ends_with('>')
}

fn maybe_first_user_request_from_content(content: &[Value]) -> Option<String> {
    for piece in content {
        if piece.get("type").and_then(Value::as_str) != Some("input_text") {
            continue;
        }
        let Some(text) = piece.get("text").and_then(Value::as_str) else {
            continue;
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if is_instruction_text(trimmed) {
            continue;
        }
        if trimmed.starts_with("# AGENTS.md instructions for") {
            continue;
        }
        return Some(trimmed.to_string());
    }
    None
}

fn collect_messages(raw: &str) -> Vec<SessionMessage> {
    let mut messages = Vec::new();
    for_each_json_block(raw, |entry| {
        let payload = entry.get("payload");
        let Some(payload) = payload else {
            return;
        };
        if payload.get("type").and_then(Value::as_str) != Some("message") {
            return;
        }

        let role = payload
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        if role != "user" && role != "assistant" {
            return;
        }
        let content = payload.get("content").and_then(Value::as_array);
        let text = content
            .map(|items| extract_message_text(items))
            .unwrap_or_else(|| "[no text]".to_string());
        let timestamp = entry
            .get("timestamp")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        messages.push(SessionMessage {
            role,
            text,
            timestamp,
        });
    });
    messages
}

fn parse_session_summary(path: &str, raw: &str) -> SessionSummary {
    let mut cwd = String::new();
    let mut session_id = "unknown-id".to_string();
    let mut created_at = String::new();
    let mut last_message_at = String::new();
    let mut first_request: Option<String> = None;
    let mut entry_count = 0_usize;
    let mut user_command_count = 0_usize;
    let mut active_ms = 0_i64;
    let mut last_ts: Option<i64> = None;

    for_each_json_block(raw, |entry| {
        let timestamp = entry
            .get("timestamp")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if created_at.is_empty() && !timestamp.is_empty() {
            created_at = timestamp.clone();
        }
        if !timestamp.is_empty() {
            last_message_at = timestamp.clone();
        }

        if let Some(ts) = parse_timestamp_millis(&timestamp) {
            if let Some(last) = last_ts {
                let diff = ts - last;
                if diff > 0 && diff <= INTERRUPT_GAP_MS {
                    active_ms += diff.min(MAX_GAP_MS);
                }
            }
            last_ts = Some(ts);
        }

        let payload = entry.get("payload");
        let Some(payload) = payload else {
            return;
        };

        if cwd.is_empty() {
            if let Some(value) = payload.get("cwd").and_then(Value::as_str) {
                cwd = value.to_string();
            }
        }
        if session_id == "unknown-id" {
            if let Some(value) = payload.get("id").and_then(Value::as_str) {
                session_id = value.to_string();
            }
        }

        if first_request.is_none() {
            let content = payload.get("content").and_then(Value::as_array);
            if let Some(content) = content {
                first_request = maybe_first_user_request_from_content(content);
            }
        }

        if payload.get("type").and_then(Value::as_str) != Some("message") {
            return;
        }
        let role = payload
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        if role == "user" || role == "assistant" {
            entry_count += 1;
            if role == "user" {
                user_command_count += 1;
            }
        }
    });

    let project_name = cwd
        .split(&['/', '\\'][..])
        .filter(|part| !part.is_empty())
        .last()
        .unwrap_or("Unknown project")
        .to_string();

    SessionSummary {
        id: path.to_string(),
        file_name: path.rsplit('/').next().unwrap_or(path).to_string(),
        project_name,
        created_at,
        last_message_at,
        first_request: first_request.unwrap_or_else(|| NO_REQUEST_TEXT.to_string()),
        entry_count,
        user_command_count,
        session_id,
        cwd,
        active_ms,
        active_duration: format_duration(active_ms),
    }
}

fn try_spawn_detached(program: &str, args: &[String]) -> io::Result<()> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        command.creation_flags(CREATE_NEW_CONSOLE);
    }
    command.spawn().map(|_| ())
}

#[cfg(target_os = "macos")]
fn launch_unix_terminal(command: &str) -> Result<(), String> {
    let escaped = command.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!("tell application \"Terminal\" to do script \"{escaped}\"; activate");
    try_spawn_detached("osascript", &vec!["-e".into(), script])
        .map_err(|err| format!("Failed to launch Terminal.app: {err}"))
}

#[cfg(target_os = "linux")]
fn launch_unix_terminal(command: &str) -> Result<(), String> {
    let xfce_wrapped = format!("bash -lc {}", quote_posix_arg(command));
    let candidates: Vec<(&str, Vec<String>)> = vec![
        (
            "x-terminal-emulator",
            vec![
                "-e".into(),
                "bash".into(),
                "-lc".into(),
                command.to_string(),
            ],
        ),
        (
            "gnome-terminal",
            vec![
                "--".into(),
                "bash".into(),
                "-lc".into(),
                command.to_string(),
            ],
        ),
        (
            "konsole",
            vec![
                "-e".into(),
                "bash".into(),
                "-lc".into(),
                command.to_string(),
            ],
        ),
        (
            "kitty",
            vec!["bash".into(), "-lc".into(), command.to_string()],
        ),
        (
            "alacritty",
            vec![
                "-e".into(),
                "bash".into(),
                "-lc".into(),
                command.to_string(),
            ],
        ),
        ("xfce4-terminal", vec!["--command".into(), xfce_wrapped]),
        (
            "xterm",
            vec![
                "-e".into(),
                "bash".into(),
                "-lc".into(),
                command.to_string(),
            ],
        ),
    ];

    let mut last_error: Option<String> = None;
    for (program, args) in candidates {
        match try_spawn_detached(program, &args) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => last_error = Some(format!("Failed to launch {program}: {err}")),
        }
    }

    Err(last_error
        .unwrap_or_else(|| "No supported terminal emulator found to run Codex.".to_string()))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
#[allow(dead_code)]
fn launch_unix_terminal(_: &str) -> Result<(), String> {
    Err("Launching terminal is not supported on this platform.".to_string())
}

fn launch_resume_action(cwd: &str, session_id: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        if is_windows_path(cwd) {
            let script = format!(
                "Set-Location -LiteralPath {}; codex resume {}",
                quote_powershell_arg(cwd),
                quote_powershell_arg(session_id)
            );
            return try_spawn_detached(
                "powershell.exe",
                &vec!["-NoExit".into(), "-Command".into(), script],
            )
            .map_err(|err| format!("Failed to launch PowerShell: {err}"));
        }

        if is_posix_path(cwd) {
            let bash_cmd = format!(
                "cd {} && codex resume {}",
                quote_posix_arg(cwd),
                quote_posix_arg(session_id)
            );
            return try_spawn_detached("wsl.exe", &vec!["bash".into(), "-lc".into(), bash_cmd])
                .map_err(|err| format!("Failed to launch WSL: {err}"));
        }

        return Err("Unsupported session cwd format.".to_string());
    }

    #[cfg(not(target_os = "windows"))]
    {
        if !is_posix_path(cwd) {
            return Err("Unsupported session cwd format.".to_string());
        }
        let command = format!(
            "cd {} && codex resume {}",
            quote_posix_arg(cwd),
            quote_posix_arg(session_id)
        );
        launch_unix_terminal(&command)
    }
}

fn launch_new_session_action(cwd: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        if is_windows_path(cwd) {
            let script = format!(
                "Set-Location -LiteralPath {}; codex",
                quote_powershell_arg(cwd)
            );
            return try_spawn_detached(
                "powershell.exe",
                &vec!["-NoExit".into(), "-Command".into(), script],
            )
            .map_err(|err| format!("Failed to launch PowerShell: {err}"));
        }

        if is_posix_path(cwd) {
            let bash_cmd = format!("cd {} && codex", quote_posix_arg(cwd));
            return try_spawn_detached("wsl.exe", &vec!["bash".into(), "-lc".into(), bash_cmd])
                .map_err(|err| format!("Failed to launch WSL: {err}"));
        }

        return Err("Unsupported session cwd format.".to_string());
    }

    #[cfg(not(target_os = "windows"))]
    {
        if !is_posix_path(cwd) {
            return Err("Unsupported session cwd format.".to_string());
        }
        let command = format!("cd {} && codex", quote_posix_arg(cwd));
        launch_unix_terminal(&command)
    }
}

fn move_session_to_trash(rel_path: &str) -> Result<(String, String, String), String> {
    let root = resolve_sessions_root();
    let original_rel_path = normalize_relative_jsonl_path(rel_path)?;
    if original_rel_path.starts_with(&format!("{TRASH_DIR_NAME}/")) {
        return Err("Trash sessions cannot be moved again.".to_string());
    }

    let source_path = root.join(&original_rel_path);
    if !source_path.exists() || !source_path.is_file() {
        return Err("Session file not found.".to_string());
    }

    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let trash_rel_path = format!(
        "{TRASH_DIR_NAME}/{unique}-{}/{}",
        std::process::id(),
        original_rel_path
    );
    let target_path = root.join(&trash_rel_path);

    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            format!(
                "Failed to create trash directory {}: {err}",
                parent.display()
            )
        })?;
    }

    fs::rename(&source_path, &target_path).map_err(|err| {
        format!(
            "Failed to move session to trash ({} -> {}): {err}",
            source_path.display(),
            target_path.display()
        )
    })?;

    if let Some(parent) = source_path.parent() {
        cleanup_empty_parents(parent, &root);
    }

    Ok((
        original_rel_path,
        trash_rel_path,
        system_time_to_rfc3339(SystemTime::now()),
    ))
}

fn restore_trash_session(trash_rel_path: &str) -> Result<(String, String), String> {
    let root = resolve_sessions_root();
    let (normalized_trash_rel_path, original_rel_path) = parse_trash_rel_path(trash_rel_path)?;
    let source_path = root.join(&normalized_trash_rel_path);
    let target_path = root.join(&original_rel_path);
    let trash_root = get_trash_root(&root);

    if !source_path.exists() || !source_path.is_file() {
        return Err("Trash session file not found.".to_string());
    }
    if target_path.exists() {
        return Err("Cannot restore: destination file already exists.".to_string());
    }

    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            format!(
                "Failed to create session directory {}: {err}",
                parent.display()
            )
        })?;
    }

    fs::rename(&source_path, &target_path).map_err(|err| {
        format!(
            "Failed to restore session ({} -> {}): {err}",
            source_path.display(),
            target_path.display()
        )
    })?;

    if let Some(parent) = source_path.parent() {
        cleanup_empty_parents(parent, &trash_root);
    }

    Ok((original_rel_path, normalized_trash_rel_path))
}

fn purge_trash_session(trash_rel_path: &str) -> Result<String, String> {
    let root = resolve_sessions_root();
    let (normalized_trash_rel_path, _) = parse_trash_rel_path(trash_rel_path)?;
    let target_path = root.join(&normalized_trash_rel_path);
    let trash_root = get_trash_root(&root);

    if !target_path.exists() || !target_path.is_file() {
        return Err("Trash session file not found.".to_string());
    }

    fs::remove_file(&target_path).map_err(|err| {
        format!(
            "Failed to permanently delete {}: {err}",
            target_path.display()
        )
    })?;
    if let Some(parent) = target_path.parent() {
        cleanup_empty_parents(parent, &trash_root);
    }

    Ok(normalized_trash_rel_path)
}

#[tauri::command]
fn load_session_summaries() -> Result<SessionSummariesPayload, String> {
    let root = resolve_sessions_root();
    let mut session_paths = Vec::new();
    collect_jsonl_files(&root, &root, true, &mut session_paths)?;

    let mut sessions = Vec::with_capacity(session_paths.len());
    for (rel, full_path) in session_paths {
        let raw = match fs::read_to_string(&full_path) {
            Ok(content) => content,
            Err(_) => continue,
        };
        sessions.push(parse_session_summary(&rel, &raw));
    }

    sessions.sort_by(|a, b| {
        let at = parse_timestamp_millis(&a.created_at).unwrap_or(i64::MIN);
        let bt = parse_timestamp_millis(&b.created_at).unwrap_or(i64::MIN);
        bt.cmp(&at)
    });

    Ok(SessionSummariesPayload {
        root_path: root.to_string_lossy().into_owned(),
        sessions,
    })
}

#[tauri::command]
fn load_trash_session_summaries() -> Result<TrashSessionSummariesPayload, String> {
    let root = resolve_sessions_root();
    let trash_root = get_trash_root(&root);

    if !trash_root.exists() {
        return Ok(TrashSessionSummariesPayload {
            root_path: root.to_string_lossy().into_owned(),
            sessions: vec![],
        });
    }

    let mut trash_paths = Vec::new();
    collect_jsonl_files(&root, &trash_root, false, &mut trash_paths)?;

    let mut sessions: Vec<TrashSessionSummary> = Vec::new();
    for (rel, full_path) in trash_paths {
        let (trash_rel_path, original_rel_path) = match parse_trash_rel_path(&rel) {
            Ok(parsed) => parsed,
            Err(_) => continue,
        };

        let raw = fs::read_to_string(&full_path).unwrap_or_default();
        let summary = parse_session_summary(&original_rel_path, &raw);
        let metadata = match fs::metadata(&full_path) {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        let trashed_at = metadata
            .created()
            .or_else(|_| metadata.modified())
            .map(system_time_to_rfc3339)
            .unwrap_or_else(|_| system_time_to_rfc3339(SystemTime::now()));

        sessions.push(TrashSessionSummary {
            session: summary,
            trash_rel_path,
            original_rel_path,
            trashed_at,
        });
    }

    sessions.sort_by(|a, b| {
        let at = parse_timestamp_millis(&a.trashed_at).unwrap_or(i64::MIN);
        let bt = parse_timestamp_millis(&b.trashed_at).unwrap_or(i64::MIN);
        bt.cmp(&at)
    });

    Ok(TrashSessionSummariesPayload {
        root_path: root.to_string_lossy().into_owned(),
        sessions,
    })
}

#[tauri::command]
fn load_session_messages(rel_path: String) -> Result<SessionMessagesPayload, String> {
    let root = resolve_sessions_root();
    let normalized = normalize_relative_jsonl_path(&rel_path)?;
    let full_path = root.join(&normalized);
    if !full_path.exists() || !full_path.is_file() {
        return Err("Session file not found.".to_string());
    }

    let raw = fs::read_to_string(&full_path)
        .map_err(|err| format!("Failed to read session {}: {err}", full_path.display()))?;
    let messages = collect_messages(&raw);

    Ok(SessionMessagesPayload {
        rel_path: normalized,
        messages,
    })
}

#[tauri::command]
fn run_session_action(request: SessionActionRequest) -> Result<SessionActionResponse, String> {
    match request.action.trim() {
        "resume" => {
            let cwd = request.cwd.unwrap_or_default().trim().to_string();
            let session_id = request.session_id.unwrap_or_default().trim().to_string();
            if cwd.is_empty() || session_id.is_empty() {
                return Err("Missing required fields for resume.".to_string());
            }
            launch_resume_action(&cwd, &session_id)?;
            Ok(SessionActionResponse::success())
        }
        "new-session" => {
            let cwd = request.cwd.unwrap_or_default().trim().to_string();
            if cwd.is_empty() {
                return Err("Missing required field: cwd.".to_string());
            }
            launch_new_session_action(&cwd)?;
            Ok(SessionActionResponse::success())
        }
        "remove" => {
            let rel_path = request.rel_path.unwrap_or_default().trim().to_string();
            if rel_path.is_empty() {
                return Err("Missing required field: relPath.".to_string());
            }
            let (original_rel_path, trash_rel_path, trashed_at) = move_session_to_trash(&rel_path)?;
            Ok(SessionActionResponse {
                ok: true,
                original_rel_path: Some(original_rel_path),
                trash_rel_path: Some(trash_rel_path),
                trashed_at: Some(trashed_at),
            })
        }
        "restore" => {
            let trash_rel_path = request
                .trash_rel_path
                .unwrap_or_default()
                .trim()
                .to_string();
            if trash_rel_path.is_empty() {
                return Err("Missing required field: trashRelPath.".to_string());
            }
            let (original_rel_path, normalized_trash_rel_path) =
                restore_trash_session(&trash_rel_path)?;
            Ok(SessionActionResponse {
                ok: true,
                original_rel_path: Some(original_rel_path),
                trash_rel_path: Some(normalized_trash_rel_path),
                trashed_at: None,
            })
        }
        "purge-trash" => {
            let trash_rel_path = request
                .trash_rel_path
                .unwrap_or_default()
                .trim()
                .to_string();
            if trash_rel_path.is_empty() {
                return Err("Missing required field: trashRelPath.".to_string());
            }
            let normalized_trash_rel_path = purge_trash_session(&trash_rel_path)?;
            Ok(SessionActionResponse {
                ok: true,
                original_rel_path: None,
                trash_rel_path: Some(normalized_trash_rel_path),
                trashed_at: None,
            })
        }
        _ => Err("Unsupported action.".to_string()),
    }
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            load_session_summaries,
            load_trash_session_summaries,
            load_session_messages,
            run_session_action
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
