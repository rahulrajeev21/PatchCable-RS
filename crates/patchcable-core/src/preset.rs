//! Saves and loads cables. The file format is shared with the original PatchCable:
//!
//! ```text
//! # PatchCable Preset v1
//! CABLE|<source name>|<destination name>|<gain>|<1 if muted, else 0>
//! ```

use crate::graph::{NodeId, NodeSide, Switchboard};

const HEADER: &str = "# PatchCable Preset v1\n";

pub fn save(board: &Switchboard) -> String {
    let mut text = String::from(HEADER);
    for cable in board.cables() {
        if let (Some(src), Some(dst)) = (board.node(cable.source), board.node(cable.dest)) {
            text.push_str(&format!(
                "CABLE|{}|{}|{:.3}|{}\n",
                src.name,
                dst.name,
                cable.gain,
                u8::from(cable.muted)
            ));
        }
    }
    text
}

/// Replaces all cables with the ones in `text`, and returns how many were plugged in.
/// Lines that are malformed, or that name a device or app that is not present, are skipped.
pub fn load(board: &mut Switchboard, text: &str) -> usize {
    board.clear_cables();
    text.lines()
        .filter(|line| load_line(board, line.trim()).is_some())
        .count()
}

fn load_line(board: &mut Switchboard, line: &str) -> Option<()> {
    let body = line.strip_prefix("CABLE|")?;
    let (rest, muted) = body.rsplit_once('|')?;
    let (names, gain) = rest.rsplit_once('|')?;
    let (source, dest) = find_nodes(board, names)?;

    let cable = board.connect(source, dest).ok()?;
    if let Ok(gain) = gain.parse() {
        board.set_gain(cable, gain);
    }
    if muted == "1" {
        board.toggle_mute(cable);
    }
    Some(())
}

/// Splits `source|destination`. A name may itself contain `|`, so every split is tried.
fn find_nodes(board: &Switchboard, names: &str) -> Option<(NodeId, NodeId)> {
    names.match_indices('|').find_map(|(at, _)| {
        let source = board.node_by_name(&names[..at], NodeSide::Source)?;
        let dest = board.node_by_name(&names[at + 1..], NodeSide::Destination)?;
        Some((source.id, dest.id))
    })
}
