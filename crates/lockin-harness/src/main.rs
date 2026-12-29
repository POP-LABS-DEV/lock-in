use clap::{Parser, Subcommand};

use lockin_harness::RunOpts;

#[derive(Parser)]
#[command(
    name = "lockin-harness",
    about = "Lock-In v2 emulator device-test harness. Talks only to loopback shard serials."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Lint vectors, scenarios, and `TamperKind` enums. No device.
    Check,
    /// Install harness APKs on the golden emulator and save the provisioned snapshot.
    Provision,
    /// Run scenarios on emulator shard copies of the golden AVD.
    Run(RunArgs),
    /// Rerun scenarios from the latest summary whose outcome was not passed.
    Failing(FailingArgs),
    /// Print the path of the latest report.html.
    Report,
    /// Create the eval user and directories. Does not write a key.
    EvalInit,
    /// Store a passphrase in the session keyring and write the verifier header.
    EvalPass,
    /// Encrypt the drop folder and shred the plaintext that sealed.
    EvalSeal,
    /// Copy one file into the drop, seal it, and shred the drop copy.
    EvalAdd {
        #[arg(long)]
        file: std::path::PathBuf,
        #[arg(long)]
        shred: bool,
    },
    /// Open sealed and safe files on an emulator that is already listening.
    EvalOpen,
    /// Decrypt one sealed object into a directory. The passphrase stays in the keyring.
    EvalCopy {
        #[arg(long)]
        id: String,
        #[arg(long)]
        dest: std::path::PathBuf,
    },
}

#[derive(Parser, Debug)]
struct RunArgs {
    /// Scenario id. Repeat the flag to select more than one. Omitted runs every scenario.
    #[arg(long = "scenario", value_name = "ID")]
    scenario: Vec<String>,
    /// Tag filter. A scenario matches if it has any listed tag.
    #[arg(long = "tag", value_name = "TAG")]
    tag: Vec<String>,
    /// Vector id. Selects scenarios listed on that vector.
    #[arg(long = "vector", value_name = "VECTOR")]
    vector: Vec<String>,
    /// Repeats per scenario on the same shard. The first sample is dropped from mark percentiles.
    #[arg(long, default_value_t = 1)]
    repeat: u32,
    /// Parallel emulator shards. Default 1. Refuses above `LOCKIN_HARNESS_MAX_SHARDS` (default 4).
    #[arg(long, default_value_t = 1)]
    shards: u32,
    /// Leave emulator shards running instead of down-all.
    #[arg(long)]
    keep: bool,
}

#[derive(Parser, Debug)]
struct FailingArgs {
    /// Repeats per failing scenario.
    #[arg(long, default_value_t = 1)]
    repeat: u32,
    /// Parallel emulator shards for the rerun.
    #[arg(long, default_value_t = 1)]
    shards: u32,
    /// Leave emulator shards running instead of down-all.
    #[arg(long)]
    keep: bool,
}

impl RunArgs {
    fn into_opts(self) -> RunOpts {
        RunOpts {
            scenarios: self.scenario,
            tags: self.tag,
            vectors: self.vector,
            repeat: self.repeat,
            shards: self.shards,
            keep: self.keep,
        }
    }
}

impl FailingArgs {
    fn into_opts(self) -> RunOpts {
        RunOpts {
            scenarios: Vec::new(),
            tags: Vec::new(),
            vectors: Vec::new(),
            repeat: self.repeat,
            shards: self.shards,
            keep: self.keep,
        }
    }
}

fn main() {
    let cli = Cli::parse();
    let root = lockin_harness::find_root();
    let result = match cli.cmd {
        Cmd::Check => lockin_harness::cmd_check(&root),
        Cmd::Provision => lockin_harness::cmd_provision(&root),
        Cmd::Run(args) => lockin_harness::cmd_run(&root, &args.into_opts()),
        Cmd::Failing(args) => lockin_harness::cmd_failing(&root, &args.into_opts()),
        Cmd::Report => lockin_harness::cmd_report(&root),
        Cmd::EvalInit => lockin_harness::cmd_eval_init(&root),
        Cmd::EvalPass => lockin_harness::cmd_eval_pass(),
        Cmd::EvalSeal => lockin_harness::cmd_eval_seal(),
        Cmd::EvalAdd { file, shred } => lockin_harness::cmd_eval_add(&file, shred),
        Cmd::EvalOpen => lockin_harness::cmd_eval_open(&root),
        Cmd::EvalCopy { id, dest } => lockin_harness::cmd_eval_copy(&id, &dest),
    };
    match result {
        Ok(0) => {}
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(err.exit_code());
        }
    }
}
