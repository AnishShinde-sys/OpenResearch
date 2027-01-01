use crate::plane::local_plane::invoke;
use api::ProjectIdPath;
use chats::commands::lab::{GetLab, LabAction, UpdateLab};
use system::error::Result;

#[derive(clap::Args, Debug)]
pub struct LabArgs {
    /// Project ID; defaults to the current agent's project.
    #[arg(long, global = true)]
    project: Option<String>,
    #[command(subcommand)]
    command: LabCommand,
}

#[derive(clap::Subcommand, Debug)]
enum LabCommand {
    /// Save this chat as the project's Tinker orchestrator.
    Init {
        #[arg(long)]
        base_model: String,
        #[arg(long)]
        goal: String,
        #[arg(long)]
        evaluation: String,
    },
    /// Read the lab, recorded checkpoints and experiment inputs.
    View,
    /// Record a save_state checkpoint produced by an OpenResearch run.
    Record {
        run: String,
        path: String,
        #[arg(long)]
        note: String,
    },
    /// Create an experiment from any recorded checkpoint and its code commit.
    Branch {
        checkpoint: String,
        #[arg(long)]
        title: String,
    },
    /// Select the best checkpoint, retaining every earlier result.
    Select {
        checkpoint: String,
        #[arg(long)]
        reason: String,
    },
}

pub async fn run(args: LabArgs) -> Result<()> {
    let project = ProjectIdPath {
        id: args
            .project
            .unwrap_or_else(|| crate::local::resolve::CURRENT_PROJECT.into()),
    };
    let action = match args.command {
        LabCommand::View => {
            println!(
                "{}",
                serde_json::to_string_pretty(&invoke::<GetLab>(&project, &()).await?)?
            );
            return Ok(());
        }
        LabCommand::Init {
            base_model,
            goal,
            evaluation,
        } => LabAction::Init {
            base_model,
            goal,
            evaluation,
        },
        LabCommand::Record { run, path, note } => LabAction::Record { run, path, note },
        LabCommand::Branch { checkpoint, title } => LabAction::Branch { checkpoint, title },
        LabCommand::Select { checkpoint, reason } => LabAction::Select { checkpoint, reason },
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&invoke::<UpdateLab>(&project, &action).await?)?
    );
    Ok(())
}
