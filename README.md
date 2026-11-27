# PORTSCOPE

**PORTSCOPE** is a monochrome Rust desktop port, socket, and process inspector for Windows, designed as a quiet Swiss-typographic precision instrument.

---

## Design Philosophy

- **Pure Monochrome (`NOIR` `#060607` / `PAPER` `#F4F3EE`)** — Zero RGB accent colors, zero gradients, zero drop shadows, zero nested rounded cards. Hierarchy is expressed purely through luminance contrast, 1px hairlines, negative space, and stark monochrome inversion.
- **Borderless Integrated Frame** — Custom 48px draggable titlebar with 8-direction edge resize, 28px bottom telemetry rail, and an asymmetric `58.5% / 41.5%` split separating the **Left Exhibition Stage** (26px dot-grid) from the **Right Editorial Inspector**.
- **Embedded Studio Typography** — Statically embedded `Space Grotesk Medium`, `IBM Plex Mono Medium`, `Space Mono Regular`, and `JetBrains Mono Regular` with modern Japanese system font fallback.

---

## Exhibition Modes

All four visualizers live inside a unified crop-marked gallery plate and support direct mouse interaction and 1200×840 vector SVG poster export (`SVG`):

| Mode | Cutout | Interaction |
|---|---|---|
| **`01 ORBIT`** | `[ ORBIT ]` | Concentric polar scope (`SYS <1024`, `APP`, `PEER`) with animated pulse dots along active connections; hover isolates routes, click selects socket |
| **`02 CIRCUIT`** | `[ CIRCUIT ]` | Process-to-port 45°/90° octilinear bus schematic; hover a process block to isolate all sockets of its PID, click any block/pad to inspect |
| **`03 TIMELINE`** | `[ TIMELINE ]` | 4-channel stacked live oscilloscope (`LISTEN`, `ACTIVE`, `RX RATE`, `TX RATE`) over a 60-sample rolling window with vertical hover scrubber |
| **`04 CONSOLE`** | `[ CONSOLE ]` | Clean monochrome fixed-width live socket table with blinking cursor; hover highlights row, click selects socket |

---

## Capabilities

- **Background Live Scanner (`src/scanner.rs`)** — Non-blocking worker thread inspecting Windows TCP/UDP (IPv4 & IPv6) sockets via `netstat -ano` (`CREATE_NO_WINDOW`) enriched with `sysinfo` process metadata (PID, executable path, memory MB, CPU%), well-known service classification, and live per-interface RX/TX throughput.
- **4 Inspector Tabs (`src/app.rs`)** — `LISTEN`, `ACTIVE`, `WATCH`, and `TRAFFIC` with live search/filtering, 1-click copy (`127.0.0.1:PORT` / process path), Privacy Mask (`MASK`), and a safe 2-step **`KILL` → `CONFIRM KILL`** process terminator.
- **Persistent Watchlist & Settings (`src/store.rs`)** — Saved to `%APPDATA%\portscope\state.json`. Ships with default developer ports (`3000`, `5173`, `5432`, `8080`) with live `UP ●` / `DOWN ○` detection and state-change banners.
- **Keyboard Shortcuts** — `Ctrl+,` Settings modal, `R` manual refresh, `Esc` close modal / disarm kill.

---

## Build

```powershell
cargo build --release
```

Binary output: `target\release\portscope.exe`
