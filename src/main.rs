use clap::Parser;
use devreaper::cli::{Cli, run_command};
use devreaper::config::Config;
use devreaper::i18n::{init_lang, tr};
use devreaper::tui::run_tui;

fn main() {
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let cli = Cli::parse();
    let cfg = Config::load();
    init_lang(cli.lang.as_deref(), &cfg.language);

    let result: Result<i32, String> = match cli.command {
        None => run_tui(cfg).map(|()| 0),
        Some(cmd) => run_command(cmd),
    };

    match result {
        Ok(0) => {}
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("{}: {err}", tr("devreaper 错误", "devreaper error"));
            std::process::exit(1);
        }
    }
}
