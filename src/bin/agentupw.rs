//! Same commands as `agentup`, built without a console so autostart stays quiet.
#![windows_subsystem = "windows"]

fn main() {
    std::process::exit(agentup::cli::main_with_args());
}
