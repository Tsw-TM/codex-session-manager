# Codex Sessions Manager

Codex Sessions Manager is a Tauri desktop app for browsing and managing local Codex session archives (`.jsonl`).

## Runtime Model

This project now targets **Tauri-only runtime**.
- Frontend: Vue 3 + Vuetify + Vite (embedded in Tauri WebView)
- Backend logic: Rust commands exposed through Tauri `invoke`
- No standalone web server mode is maintained

## Prerequisites

- Node.js 20+
- npm 10+
- Rust stable toolchain (`rustup`)
- Tauri platform prerequisites
  - Windows: Microsoft C++ Build Tools
  - macOS: Xcode Command Line Tools
  - Linux: WebKitGTK + build essentials

## Install

```bash
npm install
```

## Run (Development)

```bash
npm run tauri:dev
```

## Build (Desktop App)

```bash
npm run tauri:build
```

## Session Path Resolution

Runtime session root is resolved in this order:
1. `SESSIONS_ROOT_PATH` environment variable (if set)
2. OS default:
   - Linux/macOS: `~/.codex/sessions`
   - Windows: `C:/Users/<user>/.codex/sessions`
3. Fallback: `<project>/sessions`

### Optional: set `SESSIONS_ROOT_PATH`

PowerShell:

```powershell
$env:SESSIONS_ROOT_PATH = "C:/Users/<user>/.codex/sessions"
npm run tauri:dev
```

Bash:

```bash
SESSIONS_ROOT_PATH="/home/<user>/.codex/sessions" npm run tauri:dev
```

## Features

- Browse local Codex sessions
- View parsed conversation messages
- Resume a session or start a new session from the UI
- Move sessions to trash, restore, and purge
- Group sessions by project/date and inspect activity metrics

## License

MIT
