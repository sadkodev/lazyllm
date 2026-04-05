use std::path::PathBuf;
use std::sync::Arc;

use lazyllm::application::ChatService;
use lazyllm::application::ports::chat_repository::ConfigRepository;
use lazyllm::infrastructure::config::global_config::FileConfigRepository;
use lazyllm::infrastructure::llm_api::initialize_llm_components;
use lazyllm::infrastructure::repository::in_memory::InMemoryChatRepository;
use lazyllm::ui::tui::Tui;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Config repository now automatically points to ~/.config/lazyllm/config.toml
    let config_repository = FileConfigRepository::new();

    // Load or create default global config
    let global_config = config_repository.load()?;
    global_config.validate()?;

    let (llm_provider, current_model) = initialize_llm_components(&global_config)?;

    // Use the refactored in-memory repository
    let chat_repository = Box::new(InMemoryChatRepository::new());

    let mut chat_service_instance = ChatService::new(
        llm_provider,
        chat_repository,
        current_model,
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    );
    
    chat_service_instance.initialize().await?;
    let chat_service = Arc::new(tokio::sync::Mutex::new(chat_service_instance));

    let tui = Tui::new(chat_service.clone(), &global_config)?;
    tui.run().await?;

    Ok(())
}
