//! Chooses which channels of a device or app to connect to PatchCable's own stereo or mono streams.

/// One channel of something that plays or records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub id: u32,
    /// Its place among the ports of the same device or app.
    pub index: u32,
    /// The channel's position, such as `FL` for front left or `AUX0` for an unnamed one.
    pub channel: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Both,
    Neither,
}

fn side(channel: &str) -> Side {
    match channel {
        "AUX0" => Side::Left,
        "AUX1" => Side::Right,
        c if c.starts_with("AUX") || c.contains("LFE") => Side::Neither,
        c if c.ends_with('L') || c == "FLC" => Side::Left,
        c if c.ends_with('R') || c == "FRC" => Side::Right,
        _ => Side::Both,
    }
}

/// Mixes every channel of a source down to our stereo stream. Returns pairs of an output port and an input port.
pub fn capture_links(source: &[Port], ours: &[Port]) -> Vec<(u32, u32)> {
    let mut links = Vec::new();
    for port in source {
        let from = match side(&port.channel) {
            _ if source.len() == 1 => Side::Both,
            side => side,
        };
        for our in ours {
            if from == Side::Both || (from != Side::Neither && from == side(&our.channel)) {
                links.push((port.id, our.id));
            }
        }
    }
    links
}

/// Connects our stream to the front channels of an output, or to its only one.
pub fn render_links(ours: &[Port], output: &[Port]) -> Vec<(u32, u32)> {
    let mut by_index: Vec<&Port> = output.iter().collect();
    by_index.sort_by_key(|p| p.index);
    let front = |names: [&str; 2], fallback: usize| {
        let named = by_index
            .iter()
            .find(|p| names.contains(&p.channel.as_str()));
        named.or(by_index.get(fallback)).map(|p| p.id)
    };
    let (left, right) = (front(["FL", "AUX0"], 0), front(["FR", "AUX1"], 1));
    ours.iter()
        .filter_map(|our| {
            let to = if side(&our.channel) == Side::Right {
                right
            } else {
                left
            };
            to.map(|to| (our.id, to))
        })
        .collect()
}
