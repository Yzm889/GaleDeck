use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct GuiArgs {
    pub simulate: bool,
    pub data_dir: Option<PathBuf>,
    pub screenshot: Option<PathBuf>,
    pub page: Option<String>,
    pub exit_after_ms: Option<u64>,
    /// Documentation/screenshot helper: apply a named demo action once.
    pub demo_action: Option<String>,
    /// Documentation/screenshot helper: seed N synthetic history samples.
    pub demo_history: usize,
    pub width: i32,
    pub height: i32,
}

impl Default for GuiArgs {
    fn default() -> Self {
        Self {
            simulate: false,
            data_dir: None,
            screenshot: None,
            page: None,
            exit_after_ms: None,
            demo_action: None,
            demo_history: 0,
            width: 1440,
            height: 900,
        }
    }
}
