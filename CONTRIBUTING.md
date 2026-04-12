# Contributing to LazyLLM

Thank you for considering contributing to LazyLLM! We welcome contributions from the community.

## How to Contribute

### Reporting Issues

Before submitting an issue, please check if it has already been reported. When submitting an issue, please include:

- A clear and descriptive title
- Steps to reproduce the issue
- Expected behavior vs. actual behavior
- Your environment (OS, Rust version, etc.)
- Any relevant logs or error messages

### Pull Requests

1. Fork the repository
2. Create a new branch for your feature or bug fix
3. Make your changes
4. Ensure your code follows the project's coding standards
5. Add tests for new functionality
6. Update documentation as needed
7. Submit a pull request

## Development Setup

### Prerequisites

- Rust 1.56 or later
- Git
- Any LLM provider you wish to develop against (Ollama, Gemini API key, etc.)

### Building from Source

```bash
# Clone the repository
git clone <repository-url>
cd lazylldm

# Build the project
cargo build

# Run tests
cargo test

# Run the application
cargo run
```

### Code Style

We follow the standard Rust formatting guidelines. Please run `cargo fmt` before submitting your pull request.

We also use `clippy` for linting. Please ensure there are no clippy warnings in your code.

## Documentation

If your contribution changes how LazyLLM works, please update the documentation accordingly. Documentation files are located in the `docs/` directory.

## License

By contributing to LazyLLM, you agree that your contributions will be licensed under the MIT License.
