use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "kurobe",
    version,
    about = "System monitor daemon for TURZX / Turing 3.5-inch USB displays"
)]
#[command(arg_required_else_help = true)]
pub struct Cli {
    #[arg(long, global = true)]
    pub config_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    pub state_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    pub runtime_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    pub verbose: bool,
}
