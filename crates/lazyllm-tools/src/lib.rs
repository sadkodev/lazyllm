pub mod handlers {
    pub mod background_research;
    pub mod file_replace;
    pub mod file_write;
    pub mod mod;
    pub mod nvim_exec_command;
    pub mod nvim_get_diagnostics;
    pub mod nvim_insert;
    pub mod nvim_read_file;
    pub mod nvim_replace_lines;
    pub mod read_file;
    pub mod shell_command;
}
pub mod mod;
pub mod tool_executor;
pub mod tool_protocol;
pub mod tool_trait;
