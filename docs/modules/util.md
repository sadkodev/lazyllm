# Utility Module Documentation

The util module contains utility functions and helper types used throughout the LazyLLM application. These are general-purpose functions that don't belong to any specific domain concern but provide common functionality.

## Contents

### Project Structure (`src/util.rs`)
Defines the `Project` struct and related utility functions for system integration.

#### Project Struct
- `name`: Application name
- `version`: Version from Cargo.toml (via `env!("CARGO_PKG_VERSION")`)
- Provides structured access to build metadata

#### Wayland Integration Functions
These functions provide clipboard integration for Wayland-based Linux systems:

##### `wayland_copy(text: &str) -> Result<(), String>`
- Copies text to the system clipboard using `wl-copy` command
- Returns `Ok(())` on success, `Err(String)` on failure
- Handles spawning the process, writing to stdin, and waiting for completion
- Error cases include:
  - Failed to spawn wl-copy process
  - Failed to open stdin for wl-copy
  - Failed to write to wl-copy
  - wl-copy exited with error

##### `wayland_paste() -> Result<String, String>`
- Pastes text from the system clipboard using `wl-paste` command
- Returns `Ok(String)` with clipboard contents on success
- Returns `Err(String)` on failure
- Error cases include:
  - Failed to run wl-paste process
  - wl-paste exited with error

## Usage

These utilities are primarily used for:
- Clipboard operations in the UI (copy/paste functionality)
- System integration features
- Build metadata access

## Platform Specificity

Note: The Wayland clipboard functions are specific to Linux systems running Wayland display server with `wl-clipboard` utilities installed. On other platforms (X11, Windows, macOS), alternative clipboard implementations would be needed.

## Dependencies

- `serde`: For serialization/deserialization of the Project struct
- `std::process::Command`: For spawning system commands
- `std::io::Write`: For writing to process stdin

## Testing

These functions can be tested by:
- Mocking the Command execution
- Testing error conditions
- Verifying successful execution paths
- Integration testing with actual wl-clipboard utilities (when available)

