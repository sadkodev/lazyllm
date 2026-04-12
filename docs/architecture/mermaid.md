# Architecture Diagram

```mermaid
graph TD
    %% Layers
    subgraph UI["UI Layer (src/ui)"]
        TUI[TUI Implementation]
        Components[UI Components]
        EventHandler[Event Handling]
        TerminalMgr[Terminal Manager]
    end
    
    subgraph APP["Application Layer (src/application)"]
        ChatService[Chat Service]
        UseCases[Use Cases]
        Ports[Ports/Interfaces]
    end
    
    subgraph DOMAIN["Domain Layer (src/domain)"]
        Entities[Entities<br/>Chat, Message, Model, etc.]
        Services[Domain Services]
        Security[Security Policies]
    end
    
    subgraph INFRA["Infrastructure Layer (src/infrastructure)"]
        LLMProviders[LLM Providers<br/>Ollama, Gemini, etc.]
        Config[Configuration]
        Repositories[Persistence Repositories]
        Tools[Tool Implementations]
        SecurityImpl[Security Implementations]
    end
    
    %% Data Flow
    TUI -->|User Input| EventHandler
    EventHandler --> ChatService
    ChatService -->|Process Input| UseCases
    UseCases -->|Business Logic| Entities
    Entities -->|Persistence| Repositories
    ChatService -->|LLM Requests| LLMProviders
    LLMProviders -->|Response| ChatService
    ChatService -->|Update State| TUI
    
    %% Dependencies
    ChatService -->|Implements| Ports
    Ports -->|Defined in| Application
    LLMProviders -->|Implements| Ports
    Repositories -->|Implements| Ports
    
    %% Cross-cutting
    Security -->|Applied to| ChatService
    SecurityImpl -->|Applied to| LLMProviders
    Config -->|Used by| ChatService
    Config -->|Used by| LLMProviders
    Tools -->|Used by| ChatService
    
    %% Styling
    classDef layer fill:#f9f9f9,stroke:#333,stroke-width:2px;
    classDef dataFlow stroke:#0066cc,stroke-width:2px;
    classDef dependency stroke:#666,stroke-dasharray: 5 5;
    
    class UI,APP,DOMAIN,INFRA layer;
    class TUI,Components,EventHandler,TerminalMgr layer;
    class ChatService,UseCases,Ports layer;
    class Entities,Services,Security layer;
    class LLMProviders,Config,Repositories,Tools,SecurityImpl layer;
    
    class TUI,EventHandler,ChatService,UseCases dataFlow;
    class ChatService->Ports,LLMProviders->Ports,Repositories->Ports dependency;
```
