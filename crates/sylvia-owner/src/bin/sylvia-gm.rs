//! `sylvia-gm`: product information and the explicit local browser launch (`sylvia_gm.main`).
//! The command line itself is [`sylvia_owner::webui::cli`], which `sylvia-gm-owner --webui`
//! runs too.

fn main() -> std::process::ExitCode {
    std::process::ExitCode::from(sylvia_owner::webui::cli::run())
}
