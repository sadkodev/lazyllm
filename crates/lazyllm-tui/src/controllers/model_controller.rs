use std::sync::Arc;
use lazyllm_core::ports::ChatPort;
use lazyllm_core::model::ModelProvider;

pub struct ModelController {
    port: Arc<dyn ChatPort>,
}

pub struct ModelChangeResult {
    pub provider: ModelProvider,
    pub model_name: String,
    pub context_limit: usize,
}

impl ModelController {
    pub fn new(port: Arc<dyn ChatPort>) -> Self {
        Self { port }
    }

    pub async fn load_master_prompt() -> String {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        let master_path = std::path::PathBuf::from(home)
            .join(".config/lazyllm/agent/MASTER.md");
        std::fs::read_to_string(master_path).unwrap_or_else(|_| {
            "# Master Prompt\nYou are LazyLLM, a specialized software engineering assistant.".to_string()
        })
    }

    pub async fn initialize(&self, master_prompt: String) {
        self.port.run_init(master_prompt, String::new()).await;
    }

    pub async fn switch_model(
        &self,
        provider: ModelProvider,
        model_name: &str,
    ) -> Result<ModelChangeResult, String> {
        let provider_name = provider.to_string().to_lowercase();
        let (prov, name, ctx_limit) = self.port.update_model(&provider_name, model_name).await?;
        Ok(ModelChangeResult {
            provider: prov,
            model_name: name,
            context_limit: ctx_limit,
        })
    }

    pub async fn current_model(&self) -> (String, String) {
        let model = self.port.current_model().await;
        (model.name().to_string(), model.provider().to_string())
    }

    pub fn port(&self) -> Arc<dyn ChatPort> {
        Arc::clone(&self.port)
    }
}
