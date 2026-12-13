//! Operator-only rendering commands. No world writes or generation.
use crate::{State, offline::Radius};
use pumpkin_plugin_api::{
	Context, Server,
	command::{Command, CommandError, CommandNode, CommandSender, ConsumedArgs},
	command_wit::{Arg, ArgumentType, StringType},
	commands::CommandHandler,
	permission::{Permission, PermissionDefault, PermissionLevel},
	text::TextComponent,
};
use std::sync::{Arc, Mutex};
const PERM: &str = "minedmap-pumpkin:admin";
const HELP: &str = "/minedmap fullrender [overworld|nether|end], radiusrender <blocks>, clearworld <dimension|all>, pause, resume, cancel, status, missingrender [dimension|all], budget <chunks>, timebudget <ms>, mintps <tps>, help. Offline render reads saved chunks through Pumpkin API.";
#[derive(Clone, Copy)]
enum Action {
	Full(Option<usize>),
	Missing(Option<usize>),
	Tune(u8),
	Radius,
	Clear(Option<usize>),
	Pause,
	Resume,
	Cancel,
	Status,
	Help,
}
struct Admin {
	state: Arc<Mutex<Option<State>>>,
	action: Action,
}
fn failure(s: impl AsRef<str>) -> CommandError {
	CommandError::CommandFailed(TextComponent::text(s.as_ref()))
}
fn dim(name: &str) -> Option<usize> {
	match name {
		"minecraft:overworld" => Some(0),
		"minecraft:the_nether" => Some(1),
		"minecraft:the_end" => Some(2),
		_ => None,
	}
}
impl CommandHandler for Admin {
	async fn handle(
		&self,
		sender: CommandSender,
		_server: Server,
		args: ConsumedArgs,
	) -> Result<i32, CommandError> {
		let mut guard = self
			.state
			.lock()
			.map_err(|_| failure("MinedMap state lock poisoned"))?;
		let state = guard
			.as_mut()
			.ok_or_else(|| failure("MinedMap is not loaded"))?;
		let c = &mut state.capture;
		let message = match self.action {
			Action::Help => HELP.to_owned(),
			Action::Status => c.status_json().to_string(),
			Action::Pause => {
				c.set_paused(true);
				"MinedMap rendering paused; HTTP remains available.".to_owned()
			}
			Action::Resume => {
				c.set_paused(false);
				"MinedMap rendering resumed.".to_owned()
			}
			Action::Cancel => {
				c.cancel_job();
				"MinedMap job cancelled; existing maps retained.".to_owned()
			}
			Action::Clear(d) => c.clear(d).map_err(failure)?,
			Action::Full(d) => c.start_job(d, None).map_err(failure)?,
			Action::Missing(d) => c.missing_job(d).map_err(failure)?,
			Action::Tune(k) => {
				let Arg::Simple(value) = args.get_value("value") else {
					return Err(failure("Missing numeric value"));
				};
				let n = value
					.parse::<u64>()
					.map_err(|_| failure("Expected positive integer"))?;
				c.tune(k, n).map_err(failure)?
			}
			Action::Radius => {
				let Arg::Simple(value) = args.get_value("radius") else {
					return Err(failure("Usage: /minedmap radiusrender <blocks>"));
				};
				let radius = value
					.parse::<i32>()
					.map_err(|_| failure("Radius must be an integer"))?;
				if !(1..=10000).contains(&radius) {
					return Err(failure("Radius must be 1..10000 blocks"));
				}
				let player = sender
					.as_player()
					.ok_or_else(|| failure("radiusrender requires an in-game player"))?;
				let world = player.get_world();
				if !c.matches_world(&world.get_id()) {
					return Err(failure("Player is not in the configured world"));
				}
				let d =
					dim(&world.get_dimension()).ok_or_else(|| failure("Unsupported dimension"))?;
				let (x, _, z) = player.get_position();
				if !x.is_finite()
					|| !z.is_finite()
					|| x.abs() > 30_000_000.0
					|| z.abs() > 30_000_000.0
				{
					return Err(failure("Invalid player position"));
				}
				c.start_job(
					Some(d),
					Some(Radius {
						dim: d,
						x: x.floor() as i32,
						z: z.floor() as i32,
						blocks: radius,
					}),
				)
				.map_err(failure)?
			}
		};
		drop(guard);
		sender.send_system_message(TextComponent::text(&message));
		Ok(1)
	}
}
pub async fn register(
	context: &Context,
	state: Arc<Mutex<Option<State>>>,
) -> pumpkin_plugin_api::Result<()> {
	context
		.register_permission(&Permission {
			node: PERM.into(),
			description: "Manage MinedMap offline and live rendering".into(),
			default: PermissionDefault::Op(PermissionLevel::Four),
			children: vec![],
		})
		.map_err(|e| format!("Register MinedMap permission: {e}"))?;
	let h = |action| Admin {
		state: Arc::clone(&state),
		action,
	};
	let names = ["minedmap".to_owned(), "mm".to_owned()];
	let mut full = CommandNode::literal("fullrender")
		.execute(h(Action::Full(None)))
		.then(CommandNode::literal("all").execute(h(Action::Full(None))));
	let mut missing = CommandNode::literal("missingrender")
		.execute(h(Action::Missing(None)))
		.then(CommandNode::literal("all").execute(h(Action::Missing(None))));
	let mut clear = CommandNode::literal("clearworld");
	for (name, d) in [
		("overworld", 0),
		("nether", 1),
		("the_nether", 1),
		("end", 2),
		("the_end", 2),
	] {
		missing = missing.then(CommandNode::literal(name).execute(h(Action::Missing(Some(d)))));
		full = full.then(CommandNode::literal(name).execute(h(Action::Full(Some(d)))));
		clear = clear.then(CommandNode::literal(name).execute(h(Action::Clear(Some(d)))));
	}
	clear = clear.then(CommandNode::literal("all").execute(h(Action::Clear(None))));
	let radius = CommandNode::literal("radiusrender").then(
		CommandNode::argument("radius", &ArgumentType::String(StringType::SingleWord))
			.execute(h(Action::Radius)),
	);
	let tuning = |name: &str, k: u8| {
		CommandNode::literal(name).then(
			CommandNode::argument("value", &ArgumentType::String(StringType::SingleWord))
				.execute(h(Action::Tune(k))),
		)
	};
	let command = Command::new(&names, "MinedMap administration")
		.execute(h(Action::Help))
		.then(full)
		.then(missing)
		.then(tuning("budget", 0))
		.then(tuning("timebudget", 1))
		.then(tuning("mintps", 2))
		.then(radius)
		.then(clear)
		.then(CommandNode::literal("pause").execute(h(Action::Pause)))
		.then(CommandNode::literal("resume").execute(h(Action::Resume)))
		.then(CommandNode::literal("cancel").execute(h(Action::Cancel)))
		.then(CommandNode::literal("status").execute(h(Action::Status)))
		.then(CommandNode::literal("help").execute(h(Action::Help)));
	context.register_command(command, PERM.to_string()).await;
	Ok(())
}
