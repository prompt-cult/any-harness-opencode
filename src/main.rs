use any_harness_opencode::Args;
use clap::Parser;

pub fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    any_harness_opencode::run_main(args)
}
