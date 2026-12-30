use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use crate::config::model::Config;
use crate::config::validate::LoadedConfig;

pub use crate::config::validate::{
    enforce_panel_rotation, validate_config_text, validate_home_page,
};

pub fn builtin_config_yaml() -> &'static str {
    include_str!("../../examples/config.yaml")
}

pub fn load_config_file(path: &Path, current: Option<&Config>) -> LoadedConfig {
    match fs::read_to_string(path) {
        Ok(text) => validate_config_text(&text, &path.display().to_string(), current),
        Err(error) => {
            let reason = if error.kind() == ErrorKind::NotFound {
                "file not found".to_string()
            } else {
                error.to_string()
            };
            if let Some(current) = current {
                LoadedConfig {
                    config: current.clone(),
                    warnings: vec![format!(
                        "config: {}: {reason}; keeping previous configuration",
                        path.display()
                    )],
                }
            } else {
                LoadedConfig {
                    config: Config::default(),
                    warnings: vec![format!(
                        "config: {}: {reason}; using built-in defaults",
                        path.display()
                    )],
                }
            }
        }
    }
}
