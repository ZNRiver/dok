// Modified for Dok from Terax by Crynta. See NOTICE.
mod ssh_askpass;

fn main() -> std::process::ExitCode {
    if let (Ok(address), Ok(token)) = (
        std::env::var("DOK_SSH_ASKPASS_ADDRESS"),
        std::env::var("DOK_SSH_ASKPASS_TOKEN"),
    ) {
        return if ssh_askpass::run(&address, &token).is_ok() {
            std::process::ExitCode::SUCCESS
        } else {
            std::process::ExitCode::FAILURE
        };
    }
    dok_cli::main_entry()
}
