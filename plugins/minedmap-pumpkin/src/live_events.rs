//! Event handlers only enqueue coordinates, never render or access the world storage.
use crate::cache::{DIMENSIONS, Key};
use pumpkin_plugin_api::{
	Context, Server,
	events::{BlockBreakEvent, BlockPlaceEvent, EventData, EventHandler, EventPriority},
	player::Player,
};
use std::{
	collections::BTreeMap,
	sync::{Arc, Mutex},
};
pub type Inbox = Arc<Mutex<BTreeMap<(String, Key), ()>>>;
struct Changed {
	inbox: Inbox,
}
impl Changed {
	fn enqueue(&self, p: &Player, x: i32, z: i32) {
		let w = p.get_world();
		let d = w.get_dimension();
		let Some(dim) = DIMENSIONS
			.iter()
			.position(|v| d.strip_prefix("minecraft:") == Some(*v))
		else {
			return;
		};
		let Some(k) = Key::new(
			DIMENSIONS[dim],
			&x.div_euclid(16).to_string(),
			&z.div_euclid(16).to_string(),
		) else {
			return;
		};
		if let Ok(mut q) = self.inbox.lock() {
			if q.len() < 8192 {
				q.insert((w.get_id(), k), ());
			}
		}
	}
}
impl EventHandler<BlockBreakEvent> for Changed {
	fn handle(&self, _: Server, event: EventData<BlockBreakEvent>) -> EventData<BlockBreakEvent> {
		if !event.cancelled {
			if let Some(p) = event.player.as_ref() {
				self.enqueue(p, event.block_pos.x, event.block_pos.z);
			}
		}
		event
	}
}
impl EventHandler<BlockPlaceEvent> for Changed {
	fn handle(&self, _: Server, event: EventData<BlockPlaceEvent>) -> EventData<BlockPlaceEvent> {
		if !event.cancelled && event.can_build {
			self.enqueue(&event.player, event.block_pos.x, event.block_pos.z);
		}
		event
	}
}
pub fn register(context: &Context, inbox: Inbox) -> pumpkin_plugin_api::Result<()> {
	context.register_event_handler::<BlockBreakEvent, _>(
		Changed {
			inbox: inbox.clone(),
		},
		EventPriority::Lowest,
		false,
	)?;
	context.register_event_handler::<BlockPlaceEvent, _>(
		Changed { inbox },
		EventPriority::Lowest,
		false,
	)?;
	Ok(())
}
