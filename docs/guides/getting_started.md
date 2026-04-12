# Getting Started with LazyLLM

This guide will help you get up and running with LazyLLM quickly.

## Installation

LazyLLM is a Rust-based CLI tool. To install:

```bash
# Clone the repository
git clone <repository-url>
cd lazylldm

# Build the project
cargo build --release

# The binary will be available at target/release/lazyllm
```

## Quick Start

Once built, you can run LazyLLM directly:

```bash
./target/release/lazyllm
```

## Configuration

LazyLLM uses a TOML configuration file located at `~/.config/lazyllm/config.toml` (or the path specified by the `LAZYLLM_CONFIG` environment variable).

A basic configuration might look like:

```toml
[ollama]
base_url = "http://localhost:11434"
default_model = "llama2"

[gemini]
api_key = "your-api-key-here"
default_model = "gemini-pro"

[ui]
theme = "default"
show_thinking_bar = true
```

## Basic Usage

### Starting a Chat Session

When you launch LazyLLM, you'll be presented with a model selector. Choose your preferred LLM provider and model, then start chatting.

### Key Controls

- `Enter`: Send message
- `Ctrl+C`: Cancel current operation
- `Tab`: Toggle sidebar
- `F1`: Show help
- `F2`: Toggle thinking bar
- `Ctrl+S`: Save current session
- `Ctrl+O`: Open session selector
- `Ctrl+N`: New session
- `Ctrl+Q`: Quit application

### Using Context

You can attach files to your chat context using the `@` symbol:

```
@src/main.rs
```

This will make the contents of `src/main.rs` available to the LLM for context.

## Next Steps

- Check out the [Architecture Overview](architecture/overview.md) to understand how LazyLLM is structured
- Explore the [Module Documentation](modules/) for detailed information about each component
- Refer to the [API Reference](api/) for technical details on core components
