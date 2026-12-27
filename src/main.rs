use clap::Parser;

fn main() {
    let cli = repoctl::cli::Cli::parse();
    std::process::exit(repoctl::cli::run(cli));
}
