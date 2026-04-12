# Application Module Documentation

The application module contains use cases, application services, and ports (interfaces) that define the application's responsibilities and use cases. It orchestrates the domain objects to accomplish specific tasks while remaining independent of infrastructure details.

## Application Services

### ChatService (`src/application/use_cases/chat_management.rs`)
The main orchestration service for chat interactions. Key responsibilities:

1. **Chat Lifecycle Management**:
   - Creating new chat sessions
   - Loading existing chats from repository
   - Saving chats to repository
   - Deleting chats
   - Listing available chats

2. **Active Chat Management**:
   - Tracking the currently active chat session
   - Switching between chat sessions
   - Providing access to active chat for operations

3. **Message Processing**:
   - Processing user input (including @mentions for file attachments)
   - Building conversation prompts from chat history
   - Sending messages to LLM providers
   - Receiving and storing LLM responses

4. **Model Management**:
   - Tracking the current model in use
   - Allowing model switching
   - Propagating model changes to active chat

5. **Error Handling**:
   - Defining and handling domain-specific errors
   - Translating repository and provider errors into application errors

Key Methods:
- `new()`: Create a new chat service instance
- `initialize()`: Load existing chats or create default chat
- `create_new_chat_session()`: Create and activate a new chat
- `set_active_chat()`: Switch to a different chat session
- `send_message_stream()`: Send user message and get LLM response stream
- `finalize_ai_response()`: Store LLM response in chat history
- `clear_chat()`: Clear messages in active chat
- `set_model()`: Change the model used for future interactions
- `get_available_models()`: Fetch available models from provider

## Ports (Interfaces)

The application layer defines interfaces that infrastructure must implement, following the dependency inversion principle.

### ChatRepository (`src/application/ports/chat_repository.rs`)
Abstracts chat persistence:
```rust
#[async_trait]
pub trait ChatRepository {
    async fn save_chat(&self, chat: &Chat) -> Result<(), String>;
    async fn load_chat(&self, id: &str) -> Result<Option<Chat>, String>;
    async fn delete_chat(&self, id: &str) -> Result<(), String>;
    async fn list_chats(&self) -> Result<Vec<String>, String>;
}
```

### LlmProvider (`src/application/ports/llm_provider.rs`)
Abstracts LLM backend interactions:
```rust
#[async_trait]
pub trait LlmProvider {
    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Box<dyn Stream<Item = Result<String, String>> + Send>, String>;
    
    async fn list_models(&self) -> Vec<String>;
}
```

### SessionRepository (`src/application/ports/session_repository.rs`)
Abstracts session storage:
```rust
#[async_trait]
pub trait SessionRepository {
    async fn save_session(&self, session: &Session) -> Result<(), String>;
    async fn load_session(&self, id: &str) -> Result<Option<Session>, String>;
    async fn delete_session(&self, id: &str) -> Result<(), String>;
}
```

### ShortcutRepository (`src/application/ports/shortcut_repository.rs`)
Abstracts shortcut storage:
```rust
#[async_trait]
pub trait ShortcutRepository {
    async fn save_shortcut(&self, shortcut: &Shortcut) -> Result<(), String>;
    async fn load_shortcut(&self, id: &str) -> Result<Option<Shortcut>, String>;
    async fn delete_shortcut(&self, id: &str) -> Result<(), String>;
    async fn list_shortcuts(&self) -> Result<Vec<String>, String>;
}
```

### ModelRepository (`src/application/ports/model_repository.rs`)
Abstracts model catalog access:
```rust
#[async_trait]
pub trait ModelRepository {
    async fn save_model(&self, model: &Model) -> Result<(), String>;
    async fn load_model(&self, id: &str) -> Result<Option<Model>, String>;
    async fn delete_model(&self, id: &str) -> Result<(), String>;
    async fn list_models(&self) -> Result<Vec<String>, String>;
}
```

## Use Cases

Beyond ChatService, the application module contains other use case implementations:

### Session Management (`src/application/use_cases/session_management.rs`)
Handles user session persistence and retrieval.

### Shortcut Management (`src/application/use_cases/shortcut_management.rs`)
Manages keyboard shortcut definitions and execution.

## Application Layer Characteristics

1. **Orchestrates, Doesn't Implement**: Coordinates domain objects but doesn't contain business rules
2. **Defines Contracts**: Specifies what infrastructure must provide through ports
3. **Use Case Focused**: Organized around user goals and system functionalities
4. **Infrastructure Independent**: No direct dependencies on databases, APIs, UI frameworks
5. **Testable**: Can be tested with mock implementations of ports

## Dependencies

The application layer depends on:
- Domain module (for entities and business interfaces)
- Standard library and async dependencies (tokio, futures, etc.)
- Trait definitions for async_trait

It deliberately avoids depending on infrastructure concerns.

