# LazyLLM Architecture Overview

LazyLLM is a command-line interface tool for running local LLMs with a text-based user interface (TUI). The application follows a hexagonal architecture (ports and adapters) pattern with clear separation of concerns.

## Core Architecture Principles

1. **Hexagonal Architecture**: Core domain logic is isolated from external concerns
2. **Dependency Inversion**: Dependencies point inward toward the domain
3. **Single Responsibility**: Each module has one clear purpose
4. **Testability**: Core logic can be tested without external dependencies

## Main Components

### Domain Layer (`src/domain`)
Contains business logic and entities:
- `Chat`: Represents a conversation session
- `Message`: Individual chat messages with roles (User, Assistant, System)
- `Model`: LLM model information and configuration
- `Session`: User session management
- `Shortcut`: Keyboard shortcut definitions
- `Theme`: UI theming configuration
- `Tool`: External tool integration capabilities
- `Security`: Security policies and sandboxing
- `Context`: Context management for RAG and file attachments
- `LLM`: Language model interaction definitions

### Application Layer (`src/application`)
Contains use cases and application services:
- `ChatService`: Main orchestration service for chat interactions
- Use cases for:
  - Chat management (create, load, save, delete chats)
  - Session management
  - Shortcut management

### Infrastructure Layer (`src/infrastructure`)
External concerns and technical implementations:
- LLM Providers (Ollama, Gemini, etc.)
- Configuration management
- Persistence repositories (InMemory currently)
- Security implementations (sandboxing, guardian)
- Tool implementations (file read, etc.)
- Context analysis and processing

### UI Layer (`src/ui`)
User interface components:
- TUI (Text User Interface) implementation
- Components (header, input, chat display, model picker, etc.)
- Event handling system
- Terminal management

## Data Flow

1. **User Input** → UI Components → Event Handlers → ChatService
2. **ChatService** processes input (mentions, context) → LLM Provider
3. **LLM Provider** generates response → ChatService
4. **ChatService** stores response → Repository → UI updates

## Key Interfaces (Ports)

- `LlmProvider`: Abstracts LLM backend implementations
- `ChatRepository`: Abstracts chat persistence mechanisms
- `SessionRepository`: Abstracts session storage
- `ShortcutRepository`: Abstracts shortcut storage
- `ModelRepository`: Abstracts model catalog access

## Dependencies

- `tokio`: Asynchronous runtime
- `thiserror`: Error handling
- `async_trait`: Async traits support
- `futures`: Async stream utilities
- `ratatui`: TUI framework
- `crossterm`: Terminal handling

