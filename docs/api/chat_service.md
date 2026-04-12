# ChatService API Reference

The ChatService is the main application service responsible for orchestrating chat interactions in LazyLLM.

## Overview

Located in `src/application/use_cases/chat_management.rs`, ChatService implements the core chat functionality including:
- Chat session management
- Message processing and forwarding to LLM providers
- Context enrichment (@mentions for file attachments)
- Model management
- Error handling

## Constructor

```rust
pub fn new(
    llm_provider: Box<dyn LlmProvider + Send + Sync>,
    chat_repository: Box<dyn ChatRepository + Send + Sync>,
    current_model: Model,
    root_path: PathBuf,
) -> Self
```

### Parameters
- `llm_provider`: Implementation of the LlmProvider trait for LLM interactions
- `chat_repository`: Implementation of the ChatRepository trait for persistence
- `current_model`: The initial Model to use for chats
- `root_path`: Root directory for resolving @mention file paths (sandbox boundary)

### Returns
A new ChatService instance

## Methods

### Initialization

#### `pub async fn initialize(&mut self) -> Result<(), ChatServiceError>`
Loads existing chats from repository or creates a default chat if none exist.

**Returns**: `Ok(())` on success, `Err(ChatServiceError)` on failure

### Chat Management

#### `pub async fn create_new_chat_session(&mut self, id: String) -> Result<(), ChatServiceError>`
Creates a new chat session with the given ID and sets it as active.

**Parameters**:
- `id`: Unique identifier for the new chat session

**Returns**: `Ok(())` on success, `Err(ChatServiceError)` if chat ID already exists

#### `pub fn set_active_chat(&mut self, chat_id: String) -> Result<(), ChatServiceError>`
Sets the active chat session by ID.

**Parameters**:
- `chat_id`: ID of the chat to make active

**Returns**: `Ok(())` on success, `Err(ChatServiceError::ChatNotFound)` if chat doesn't exist

#### `pub fn get_active_chat_mut(&mut self) -> Result<&mut Chat, ChatServiceError>`
Gets a mutable reference to the active chat.

**Returns**: `Ok(&mut Chat)` on success, `Err(ChatServiceError)` if no active chat or chat not found

#### `pub fn get_active_chat(&self) -> Result<&Chat, ChatServiceError>`
Gets an immutable reference to the active chat.

**Returns**: `Ok(&Chat)` on success, `Err(ChatServiceError)` if no active chat or chat not found

#### `pub fn list_chat_sessions(&self) -> Vec<String>`
Lists all available chat session IDs.

**Returns**: Vector of chat session ID strings

#### `pub async fn clear_chat(&mut self) -> Result<(), ChatServiceError>`
Clears all messages in the active chat session.

**Returns**: `Ok(())` on success, `Err(ChatServiceError)` if no active chat

### Message Processing

#### `pub async fn send_message_stream(
    &mut self,
    content: impl Into<String>,
) -> Result<
    std::pin::Pin<Box<dyn Stream<Item = Result<String, ChatServiceError>> + Send>>,
    ChatServiceError,
>`
Sends a user message and returns a stream of LLM response chunks.

**Parameters**:
- `content`: The user message content (can be any type that converts to String)

**Returns**: 
- `Ok(Stream)` yielding `Result<String, ChatServiceError>` for each chunk
- `Err(ChatServiceError)` if no active chat or other processing error

**Notes**:
- Automatically processes @mentions for file attachments
- Builds conversation prompt from chat history
- Streams response chunks as they arrive from LLM provider

#### `pub async fn finalize_ai_response(
    &mut self,
    full_response: String,
) -> Result<(), ChatServiceError>`
Stores the complete AI response in the active chat's message history.

**Parameters**:
- `full_response`: The complete response text from the LLM

**Returns**: `Ok(())` on success, `Err(ChatServiceError)` if no active chat

### Model Management

#### `pub fn set_model(&mut self, model: Model)`
Sets the model to be used for future chat interactions.

**Parameters**:
- `model`: The new Model to use

**Side Effects**:
- Updates internal current_model
- Updates model of active chat if one exists

#### `pub fn current_model(&self) -> &Model`
Gets the currently configured model.

**Returns**: Reference to the current Model

#### `pub async fn get_available_models(&self) -> Vec<String>`
Fetches the list of available models from the LLM provider.

**Returns**: Vector of model name strings

## Error Handling

The ChatService uses `ChatServiceError` for error reporting:

```rust
#[derive(Debug, Error)]
pub enum ChatServiceError {
    #[error("Chat not found: {0}")]
    ChatNotFound(String),
    #[error("LLM provider error: {0}")]
    ProviderError(String),
    #[error("Domain error: {0}")]
    DomainError(String),
    #[error("Repository error: {0}")]
    RepositoryError(String),
}
```

## Thread Safety

ChatService is not thread-safe by design. It assumes single-threaded access or external synchronization. The use of `Arc<Mutex<ChatService>>` in main.rs demonstrates the recommended pattern for sharing across async tasks.

## Dependencies

ChatService depends on:
- Application ports (LlmProvider, ChatRepository)
- Domain entities (Chat, Message, Model)
- Infrastructure utilities (Sandbox for path resolution)
- Async runtime (Tokio)
- Error handling (thiserror)
- Async traits (async_trait)

