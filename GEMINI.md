# LazyLLM

## Testing

## Project Overview

LazyLLM is a Rust-based Command Line Interface (CLI) application designed to facilitate interaction with local Large Language Models (LLMs). It features a Terminal User Interface (TUI) for an interactive chat experience, leveraging the `ratatui` and `crossterm` crates. The application is architected with a clear separation of concerns, including domain, application, infrastructure, and UI layers, making it extensible for various LLM providers. Currently, it supports Ollama and Google Gemini, with a pluggable `LlmProvider` trait for easy integration of new LLM services.

## Building and Running

The project uses Cargo, the Rust package manager.

*   **Build:**
    ```bash
    cargo build --release
    ```
*   **Run:**
    ```bash
    cargo run --release
    ```
    The application currently connects to an Ollama instance running locally on `http://localhost:11434` with the model `qwen3:4b`. Ensure an Ollama server is running and the specified model is available.
    To use the Gemini provider, adjustments in `src/main.rs` and potentially configuration files would be necessary to provide the API key and select the Gemini model.

*   **Tests:**
    ```bash
    cargo test
    ```

## Development Conventions

*   **Language:** Rust (edition 2024).
*   **Asynchronous Programming:** Uses `tokio` for asynchronous operations.
*   **Dependency Management:** `Cargo.toml` and `Cargo.lock`.
*   **UI Framework:** `ratatui` for the TUI, `crossterm` for terminal event handling.
*   **LLM Integration:** Abstracted via the `LlmProvider` trait, allowing for different LLM backends (Ollama, Gemini).
*   **Error Handling:** Uses the `thiserror` crate for custom error types.
*   **Logging:** Uses `env_logger`.
