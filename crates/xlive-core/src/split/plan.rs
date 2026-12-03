//! Which files a channel setup produces for a session.

use serde::{Deserialize, Serialize};

use crate::names::{UniqueNames, safe_name};

/// The most channels a session can have, and the number of rows in a full channel setup.
pub const MAX_CHANNELS: usize = 32;

/// What to do with one recorded channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChannelSetup {
    pub extract: bool,
    pub name: String,
    /// Write one stereo file from this channel (left) and the next one (right).
    pub stereo: bool,
}

impl Default for ChannelSetup {
    fn default() -> Self {
        Self {
            extract: true,
            name: String::new(),
            stereo: false,
        }
    }
}

/// For each channel, whether it is the right side of the channel before it. Its own settings don't
/// count then.
pub fn right_sides(channels: &[ChannelSetup]) -> Vec<bool> {
    let mut previous_pairs = false;
    channels
        .iter()
        .map(|channel| {
            let right = previous_pairs;
            previous_pairs = !right && channel.extract && channel.stereo;
            right
        })
        .collect()
}

/// One file to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Output {
    /// Recorded channels, from 0: one, or left and right.
    pub(super) channels: Vec<usize>,
    /// File name without extension.
    pub(super) name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Plan {
    pub(super) outputs: Vec<Output>,
    /// Selected channels the session doesn't have, from 0.
    pub(super) ignored: Vec<usize>,
    /// The session's last channel, if it should be paired with one the session doesn't have.
    pub(super) unpaired: Option<usize>,
}

impl Plan {
    pub(super) fn new(setup: &[ChannelSetup], session_channels: u16, number_names: bool) -> Self {
        let session_channels = usize::from(session_channels);
        let mut plan = Self::default();
        let mut names = UniqueNames::default();
        for (index, (channel, right)) in setup.iter().zip(right_sides(setup)).enumerate() {
            if index >= session_channels {
                if channel.extract || right {
                    plan.ignored.push(index);
                }
                continue;
            }
            if right || !channel.extract {
                continue;
            }
            let mut channels = vec![index];
            if channel.stereo {
                if index + 1 < session_channels {
                    channels.push(index + 1);
                } else {
                    plan.unpaired = Some(index);
                }
            }
            let name = file_name(&channels, &channel.name, number_names);
            plan.outputs.push(Output {
                name: names.claim(&name),
                channels,
            });
        }
        plan
    }
}

fn file_name(channels: &[usize], name: &str, number_names: bool) -> String {
    let number = channel_numbers(channels);
    let name = safe_name(name);
    match (number_names, name.is_empty()) {
        (true, false) => format!("{number}_{name}"),
        (true, true) => number,
        (false, false) => name,
        (false, true) => format!("Ch {number}"),
    }
}

/// `01`, or `05-06` for a pair.
fn channel_numbers(channels: &[usize]) -> String {
    let numbers: Vec<_> = channels.iter().map(|c| format!("{:02}", c + 1)).collect();
    numbers.join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(extract: bool, name: &str, stereo: bool) -> ChannelSetup {
        ChannelSetup {
            extract,
            name: name.to_owned(),
            stereo,
        }
    }

    fn files(plan: &Plan) -> Vec<(&str, &[usize])> {
        let outputs = plan.outputs.iter();
        outputs
            .map(|o| (o.name.as_str(), o.channels.as_slice()))
            .collect()
    }

    #[test]
    fn names_and_pairs() {
        let setup = [
            channel(true, "Kick", false),
            channel(false, "Unused", true),
            channel(true, "Keys", true),
            channel(false, "ignored", true),
            channel(true, "", false),
            channel(true, "kick", false),
            channel(true, "", true),
            channel(true, "", false),
        ];
        let right = [false, false, false, true, false, false, false, true];
        assert_eq!(right_sides(&setup), right);

        let plan = Plan::new(&setup, 8, true);
        let expected: [(&str, &[usize]); 5] = [
            ("01_Kick", &[0]),
            ("03-04_Keys", &[2, 3]),
            ("05", &[4]),
            ("06_kick", &[5]),
            ("07-08", &[6, 7]),
        ];
        assert_eq!(files(&plan), expected);

        let plan = Plan::new(&setup, 8, false);
        let names: Vec<_> = files(&plan).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["Kick", "Keys", "Ch 05", "kick (2)", "Ch 07-08"]);
    }

    #[test]
    fn channels_beyond_the_session_are_ignored() {
        let mut setup = vec![channel(false, "", false); MAX_CHANNELS];
        setup[7] = channel(true, "Last", true);
        setup[20] = channel(true, "", false);
        let plan = Plan::new(&setup, 8, true);
        assert_eq!(files(&plan), [("08_Last", [7].as_slice())]);
        assert_eq!(plan.ignored, [8, 20]);
        assert_eq!(plan.unpaired, Some(7));
    }
}
