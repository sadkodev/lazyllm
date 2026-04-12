# UI Module Documentation

The UI module implements the text-based user interface (TUI) for LazyLLM using the ratatui library. It handles all user interactions, display rendering, and input processing.

## UI Architecture

The UI follows a component-based architecture with clear separation between:
- **Presentation**: How things look (components, layout, styling)
- **Interaction**: How users interact (event handling, input processing)
- **Application Logic Integration**: How UI communicates with application services

## Core Components

### TUI Implementation (`src/ui/tui.rs`)
Main UI controller responsible for:
- Initializing the terminal interface
- Setting up ratatui backend
- Main event loop coordination
- Handling application lifecycle (startup, shutdown, resize)
- Delegating to components and event handlers

Key Methods:
- `new()`: Create TUI instance with chat service and configuration
- `run()`: Start the main event loop
- `handle_event()`: Process incoming events
- `draw()`: Render the UI frame

### UI Components (`src/ui/components/`)
Reusable visual elements that compose the interface:

#### Layout (`src/ui/components/layout.rs`)
- Defines screen layout structure
- Manages responsive design
- Splits screen into regions (header, chat, input, etc.)
- Handles terminal resize events

#### Header (`src/ui/components/header.rs`)
- Displays application title and status
- Shows current model and provider information
- May include connection indicators

#### Chat Display (`src/ui/components/chat.rs`)
- Renders chat messages with proper formatting
- Handles message scrolling and viewport management
- Distinguishes between user, assistant, and system messages
- Supports markdown rendering for rich message content

#### Input Field (`src/ui/components/input.rs`)
- Text input for user messages
- Handles cursor positioning and text editing
- Processes special key combinations (Enter, Ctrl+C, etc.)
- Supports @mention syntax for file attachments

#### Model Picker (`src/ui/components/model_picker.rs`)
- Dropdown/select interface for model selection
- Displays available models from LLM provider
- Handles model selection events
- Filters models by provider or capabilities

#### Thinking Bar (`src/ui/components/thinking_bar.rs`)
- Visual indicator when LLM is processing
- Shows animation or progress during generation
- Displays status messages (thinking, retrieving context, etc.)

#### Action Menu (`src/ui/components/action_menu.rs`)
- Contextual menu for available actions
- Displays keyboard shortcuts and commands
- Context-sensitive based on current focus/state

#### Bar (`src/ui/components/bar.rs`)
- Base component for UI bars (header, footer, status bars)
- Provides common styling and layout functionality

#### Markdown (`src/ui/components/markdown.rs`)
- Markdown rendering support for chat messages
- Handles syntax highlighting for code blocks
- Renders common markdown elements (headers, lists, etc.)

### Event Handling System (`src/ui/event.rs` and `src/ui/handler/`)

#### Event Definition (`src/ui/event.rs`)
- Defines UI-specific event types
- Wraps crossterm events for application consumption
- Includes custom events (tick, resize, etc.)

#### Event Handler (`src/ui/handler/event_handler.rs`)
- Main event processing logic
- Routes events to appropriate handlers
- Manages application state transitions
- Coordinates between UI components and application service

#### Shortcut Handler (`src/ui/handler/shortcut_handler.rs`)
- Processes keyboard shortcuts
- Maps key combinations to actions
- Handles global and context-specific shortcuts
- Executes corresponding application service methods

#### Terminal Manager (`src/ui/handler/terminal_manager.rs`)
- Low-level terminal operations
- Handles terminal initialization and cleanup
- Manages alternate screen buffer
- Handles signal interrupts (Ctrl+C, etc.)

### Icons (`src/ui/icons.rs`)
- Defines Unicode icons used throughout the UI
- Provides consistent visual language
- Includes icons for status, actions, and navigation

## UI Layer Responsibilities

1. **Presentation**: Render application state to the terminal
2. **Input Processing**: Convert keystrokes into meaningful actions
3. **State Reflection**: Keep UI in sync with application state
4. **Feedback Provision**: Show loading states, errors, and confirmations
5. **Accessibility**: Ensure keyboard navigability and clear visual hierarchy

## Data Flow

1. **Terminal Input** → Crossterm Events → UI Event Handler
2. **Event Handler** → Application Service Calls (ChatService methods)
3. **Application Service** → Domain Logic Updates → Repository Changes
4. **Application Service** → UI State Updates → Component Re-render
5. **Components** → Ratatui Rendering → Terminal Display

## Key UI Features

### Real-time Updates
- Chat messages appear as they're streamed from LLM
- Thinking indicator shows during processing
- Model changes take effect immediately

### Context Awareness
- @mention syntax triggers file attachment processing
- File contents are displayed as attached context
- Security sandbox ensures safe file access

### Keyboard Navigation
- Full keyboard operation without mouse
- Tab navigation between input, chat, and controls
- Contextual help shows available shortcuts
- Escape sequences for cancellation and navigation

### Customization
- Themes configurable through TOML/YAML
- Layout adapts to terminal size
- Component styling through configuration

## Technologies Used

- **Ratatui**: TUI framework for building terminal interfaces
- **Crossterm**: Cross-platform terminal handling
- **Tokio**: Async runtime for non-blocking UI updates
- **Markdown**: Optional markdown rendering for rich chat messages

## Styling and Theming

The UI supports customizable themes through:
- Color palettes (primary, secondary, background, foreground)
- Text styling (bold, italic, underline)
- Border styles and characters
- Spacing and padding configurations

Themes are loaded from configuration files and can be switched at runtime.

## Testing Approach

UI components can be tested through:
- Unit tests for individual component logic
- Integration tests for component interactions
- End-to-end tests using mock terminals
- Snapshot testing for visual regression detection

The event-driven architecture allows testing UI logic without requiring actual terminal rendering.

## Responsiveness

The UI adapts to different terminal sizes:
- Layout reflows on resize events
- Components adjust their dimensions proportionally
- Minimum size constraints prevent unusable layouts
- Scrolling accommodates content larger than viewport

