# Domain Module Documentation

The domain module contains the core business logic and entities of LazyLLM. It is completely independent of infrastructure concerns and defines what the application does, not how it does it.

## Entities

### Chat (`src/domain/chat.rs`)
Represents a conversation session with:
- Unique ID
- Collection of messages
- Associated model
- Metadata (timestamps, etc.)

Key methods:
- `new(id)`: Create a new chat session
- `add_message(role, content)`: Add a message to the chat
- `clear()`: Remove all messages
- `set_model(model)`: Change the associated LLM model
- `messages()`: Get read-only access to messages
- `model()`: Get the current model

### Message (`src/domain/message.rs`)
Individual chat message with:
- Content (text)
- Role (User, Assistant, System)
- Timestamp

Key methods:
- `new(role, content)`: Create a new message
- `content()`: Get message content
- `role()`: Get message role
- `timestamp()`: Get message timestamp

### Model (`src/domain/model.rs`)
LLM model information:
- Name/identifier
- Provider (Ollama, Gemini, etc.)
- Configuration parameters (max tokens, temperature, etc.)

Key methods:
- `new(name, provider)`: Create a model instance
- `name()`: Get model name
- `provider()`: Get model provider
- `max_tokens()`: Get maximum token limit
- `temperature()`: Get temperature setting

### Session (`src/domain/session.rs`)
User session management:
- Session ID
- User preferences
- Active chat reference
- Metadata

### Shortcut (`src/domain/shortcut.rs`)
Keyboard shortcut definitions:
- Key combination
- Associated action
- Description
- Context (when active)

### Theme (`src/domain/theme.rs`)
UI theming configuration:
- Color schemes
- Typography
- Layout preferences
- Component styles

### Tool (`src/domain/tool.rs`)
External tool integration:
- Tool definition interface
- Parameters schema
- Execution contract
- Result types

### Security (`src/domain/security.rs`)
Security policies and definitions:
- Sandbox policies
- Permission models
- Access control definitions

### Context (`src/domain/context.rs`)
Context management for RAG and file attachments:
- Context items (files, snippets, etc.)
- Context processing rules
- Attachment handling

### LLM (`src/domain/llm.rs`)
Language model interaction definitions:
- Request structures
- Response structures
- Streaming interfaces
- Model capabilities

## Value Objects

Several domain concepts are implemented as value objects:
- `MessageRole`: Enumeration of message roles (User, Assistant, System)
- `ModelProvider`: Enumeration of LLM providers (Ollama, Gemini, etc.)
- Various ID types for entities

## Domain Services

Business logic that doesn't naturally fit within entities:
- Context processing and enrichment
- Security policy enforcement
- Tool execution coordination
- Validation logic

## Key Characteristics

1. **Persistence Ignorance**: Entities don't know how they're stored
2. **No Infrastructure Dependencies**: No direct references to databases, APIs, etc.
3. **Rich Behavior**: Entities contain behavior, not just data
4. **Testability**: Pure domain logic can be unit tested in isolation
5. **Clear Boundaries**: Well-defined interfaces to application layer

## Dependencies

The domain module has minimal external dependencies:
- Standard library only
- No third-party crates
- No infrastructure concerns

This makes it highly testable and portable.

