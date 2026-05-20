# LazyLLM Documentation

Welcome to the LazyLLM documentation. LazyLLM is a command-line interface tool for running local LLMs with a text-based user interface (TUI).

## Documentation Structure

- [Architecture Overview](architecture/overview.md) - High-level system design and principles
- [Architecture Diagram](architecture/mermaid.md) - Visual representation with Mermaid syntax
- [Domain Module](modules/domain.md) - Core business logic and entities
- [Application Module](modules/application.md) - Use cases, services, and ports (interfaces)
- [Infrastructure Module](modules/infrastructure.md) - Technical implementations and external concerns
- [UI Module](modules/ui.md) - Text-based user interface components
- [Utility Module](modules/util.md) - Helper functions and types
- [API Reference](api/chat_service.md) - Detailed ChatService API documentation

## Guides

- [Configuration](guides/configuration.md) - How to configure LazyLLM
- [Getting Started](guides/getting_started.md) - First steps with LazyLLM
- [Base64 Image Strategies](guides/base64_image_strategies.md) - Best practices for sending images to LLMs

## Getting Started

See the [README.md](../README.md) for basic usage instructions.

## Code Organization

The codebase follows a hexagonal architecture (ports and adapters) pattern:

```
src/
├── application/     # Use cases, services, ports
├── domain/          # Core business logic and entities
├── infrastructure/  # Technical implementations (DB, APIs, UI)
├── ui/              # User interface components
├── util.rs          # Utility functions
├── lib.rs           # Library exports
└── main.rs          # Application entry point
```

## Key Features

- Local LLM interaction with multiple providers (Ollama, Gemini, etc.)
- Text-based user interface with real-time streaming
- Context enrichment via @mentions for file attachments
- Session and chat persistence
- Model switching during runtime
- Keyboard shortcuts for efficient navigation
- Security sandboxing for file operations
- Extensible architecture for adding new providers and features

## Contributing

Please see [CONTRIBUTING.md](../CONTRIBUTING.md) for guidelines on contributing to this project.

## License

This project is licensed under the MIT License - see [LICENSE](../LICENSE) for details.
