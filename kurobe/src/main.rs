use clap::Parser;
use kurobe::cli::Cli;

fn main() {
    let cli = Cli::parse();
    std::process::exit(kurobe::cli::run(&cli));
}
