# Infrastructure Module Documentation

The infrastructure module contains technical implementations of external concerns: databases, APIs, frameworks, and other technical details. It implements the interfaces (ports) defined in the application layer, following the dependency inversion principle.

## Infrastructure Components

### LLM Providers (`src/infrastructure/llm/`)
Concrete implementations of the `LlmProvider` port for different LLM backends:

#### Ollama Provider (`src/infrastructure/llm/ollama.rs`)
- Communicates with local Ollama API
- Handles model listing and response streaming
- Manages Ollama-specific configuration

#### Gemini Provider (`src/infrastructure/llm/gemini.rs`)
- Interfaces with Google's Gemini API
- Handles API key authentication
- Implements streaming responses

#### Provider Factory (`src/infrastructure/llm/provider_factory.rs`)
- Creates appropriate LLM provider based on configuration
- Implements `LlmProviderFactory` trait
- Default factory implementation

### Configuration Management (`src/infrastructure/config/`)
Handles application configuration loading and management:

#### Global Config (`src/infrastructure/config/global_config.rs`)
- Top-level configuration structure
- Loads from file (`~/.config/lazyllm/config.toml`)
- Provides access to all configuration sections
- Includes validation logic

#### Model Config (`src/infrastructure/config/model_config.rs`)
- Individual model configuration
- Provider type, default models, API keys
- Provider-specific settings

#### Shortcut Config (`src/infrastructure/config/shortcut_config.rs`)
- Keyboard shortcut definitions
- Key bindings and associated actions

#### Theme Config (`src/infrastructure/config/theme_config.rs`)
- UI theme configuration
- Color schemes and styling options

### Persistence Repositories (`src/infrastructure/repository/`)
Implementations of repository ports for data persistence:

#### In-Memory Repository (`src/infrastructure/repository/in_memory.rs`)
- Current implementation for development/testing
- Stores data in Rust collections (HashMap, Vec)
- Not persistent across application restarts
- Implements all repository ports (Chat, Session, Shortcut, Model)

### Security Implementation (`src/infrastructure/security/`)
Security-related technical implementations:

#### Guardian (`src/infrastructure/security/guardian.rs`)
- Main security enforcement point
- Validates requests against security policies
- Coordinates with sandbox and system info

#### Sandbox (`src/infrastructure/security/sandbox.rs`)
- File system access restriction
- Resolves safe paths for file operations
- Prevents directory traversal attacks

#### System Info (`src/infrastructure/security/system_info.rs`)
- Gathers system information for security decisions
- Platform-specific security assessments

### Tool Implementations (`src/infrastructure/tools/`)
Concrete implementations of domain tool interfaces:

#### File Read Tool (`src/infrastructure/tools/file_read.rs`)
- Reads file contents for @mention processing
- Respects sandbox restrictions
- Handles various text encodings

### Context Processing (`src/infrastructure/context/`)
Context analysis and processing implementations:

#### Context Analyzer (`src/infrastructure/context/analyzer.rs`)
- Analyzes file contents for relevance
- Implements context extraction strategies
- Prepares context for LLM consumption

### API Integration (`src/infrastructure/llm_api.rs`)
- Entry point for LLM component initialization
- Coordinates provider factory and configuration loading
- Handles initialization errors

## Infrastructure Characteristics

1. **Implements Ports**: All infrastructure components implement interfaces defined in the application layer
2. **Replaceable**: Different implementations can be swapped without changing application logic
3. **Technical Focus**: Concerned with "how" rather than "what"
4. **External Oriented**: Deals with databases, networks, filesystems, APIs
5. **Configuration Driven**: Behavior modified through configuration files

## Dependency Flow

Application Layer (Ports) → Infrastructure Layer (Implementations)

Example:
- `application::ports::llm_provider::LlmProvider` (interface)
- `infrastructure::llm::ollama::OllamaProvider` (implementation)
- `infrastructure::llm::gemini::GeminiProvider` (implementation)
- `infrastructure::llm::provider_factory::DefaultLlmProviderFactory` (creates implementations)

## Key Technologies Used

- **Async Runtime**: Tokio for asynchronous operations
- **HTTP Clients**: reqwest for API communication
- **Configuration**: serde for deserializing TOML/YAML
- **Persistence**: Currently in-memory, designed for easy swap to databases
- **Security**: Custom sandboxing implementation
- **Text Processing**: Standard Rust string manipulation

## Testing Infrastructure

Infrastructure components can be tested:
- Unit tests with mocked dependencies
- Integration tests against real services (when available)
- Contract tests to ensure port implementations are correct
- Test doubles for external services

## Future Extensibility

Designed for easy extension:
- New LLM providers: Implement `LlmProvider` trait
- New persistence: Implement repository ports
- New tools: Implement domain tool interfaces
- New security policies: Extend guardian/sandbox logic

The infrastructure layer maintains loose coupling with the application layer through well-defined interfaces, making the system highly maintainable and extensible.

