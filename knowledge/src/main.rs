//! Binary entry point: only process setup and the exit code live here.

fn main() {
    std::process::exit(marqdo_knowledge::run());
}
