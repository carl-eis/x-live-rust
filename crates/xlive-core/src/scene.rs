//! Channel names from an X32 scene file (`.scn`).
//!
//! A scene describes each console channel on a line such as `/ch/01/config "Kick" 1 RD 1`: name,
//! icon, colour and source. The source is the input the channel takes its signal from, where 1 to
//! 32 are the local inputs.

use crate::split::MAX_CHANNELS;

/// One console channel, from its `/ch/NN/config` line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SceneChannel {
    /// Empty if the channel has no name.
    pub name: String,
    /// `None` if the line doesn't give one.
    pub source: Option<u32>,
}

/// The console channels a scene describes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scene {
    /// Console channels 1 to 32, from index 0. `None` for a channel the scene doesn't describe.
    pub channels: Vec<Option<SceneChannel>>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("this is not an X32 scene file: it describes no channels")]
pub struct NoChannels;

impl Scene {
    /// Reads the `/ch/NN/config` lines and ignores everything else. If a channel appears more than
    /// once, the first line counts.
    pub fn parse(text: &str) -> Result<Self, NoChannels> {
        let mut channels = vec![None; MAX_CHANNELS];
        for line in text.lines() {
            if let Some((number, channel)) = parse_line(line)
                && channels[number - 1].is_none()
            {
                channels[number - 1] = Some(channel);
            }
        }
        if channels.iter().all(Option::is_none) {
            return Err(NoChannels);
        }
        Ok(Self { channels })
    }

    /// The name for each of a session's recorded channels, from 0, as the C tool assigns them.
    /// Recorded channel *n* takes the name of the first console channel whose source is *n*, or
    /// else the name of console channel *n*. This is only right if the card records the local
    /// inputs in order, which is the console's default routing.
    ///
    /// `None` where the scene doesn't describe the channel. An empty name stays empty, so the
    /// split names the file by its number.
    pub fn recorded_names(&self, recorded_channels: usize) -> Vec<Option<RecordedName>> {
        (1..=recorded_channels)
            .map(|recorded| {
                let by_source = self.channels.iter().position(|channel| {
                    channel
                        .as_ref()
                        .is_some_and(|c| c.source == Some(recorded as u32))
                });
                let console = by_source.unwrap_or(recorded - 1);
                let channel = self.channels.get(console)?.as_ref()?;
                Some(RecordedName {
                    name: channel.name.clone(),
                    console_channel: console + 1,
                })
            })
            .collect()
    }
}

/// A recorded channel's name, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedName {
    pub name: String,
    /// From 1.
    pub console_channel: usize,
}

/// `/ch/NN/config name icon colour source`, where the name is quoted if it is empty or has spaces.
fn parse_line(line: &str) -> Option<(usize, SceneChannel)> {
    let rest = line.trim_start_matches('\u{feff}').strip_prefix("/ch/")?;
    let (number, rest) = rest.split_at_checked(2)?;
    let rest = rest.strip_prefix("/config")?;
    // `/ch/01/config/name` and the like are other parameters.
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let number: usize = number.parse().ok()?;
    if !(1..=MAX_CHANNELS).contains(&number) {
        return None;
    }

    let rest = rest.trim_start();
    let (name, rest) = match rest.strip_prefix('"') {
        Some(quoted) => match quoted.split_once('"') {
            Some((name, rest)) => (name, rest),
            // A missing closing quote: the rest of the line is the name.
            None => (quoted, ""),
        },
        None => rest.split_once([' ', '\t']).unwrap_or((rest, "")),
    };
    // Icon, colour, source.
    let source = rest.split_whitespace().nth(2).and_then(|s| s.parse().ok());
    let channel = SceneChannel {
        name: name.trim().to_owned(),
        source,
    };
    Some((number, channel))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(name: &str, source: u32) -> Option<SceneChannel> {
        Some(SceneChannel {
            name: name.to_owned(),
            source: Some(source),
        })
    }

    /// Lines as `X32GetScene` writes them (upstream README), and as the console exports them.
    const SCENE: &str = "\u{feff}#2.1# \"Sunday\" \"\" %000000000 1 X32GetScene V1.3\r\n\
        /ch/01/config \"Kick In\" 1 RD 1\r\n\
        /ch/01/delay OFF   0.3\r\n\
        /ch/01/config/name \"Not this\"\r\n\
        /ch/02/config \"\" 1 YE 2\r\n\
        /ch/03/config Snare 43 YEi 3\r\n\
        /ch/04/config \"Vox 1\" 1 CY 6\n\
        /ch/05/config \"Gtr\" 1 GN 0\n\
        /ch/06/config \"Keys \" 1 BL 4\n\
        /ch/07/config \"Broken 1 RD 7\n\
        /ch/33/config \"Out of range\" 1 RD 1\n\
        /ch/1/config \"Short number\" 1 RD 1\n\
        /ch/32/config \"Last\" 1 WH 32\n\
        /ch/04/config \"Second line\" 1 RD 4\n";

    #[test]
    fn parses_quoted_empty_and_unquoted_names() {
        let scene = Scene::parse(SCENE).unwrap();
        assert_eq!(scene.channels.len(), 32);
        assert_eq!(scene.channels[0], channel("Kick In", 1));
        assert_eq!(scene.channels[1], channel("", 2));
        assert_eq!(scene.channels[2], channel("Snare", 3));
        assert_eq!(scene.channels[3], channel("Vox 1", 6));
        assert_eq!(scene.channels[4], channel("Gtr", 0));
        assert_eq!(scene.channels[5], channel("Keys", 4));
        let broken = scene.channels[6].as_ref().unwrap();
        assert_eq!(
            (broken.name.as_str(), broken.source),
            ("Broken 1 RD 7", None)
        );
        assert_eq!(scene.channels[7], None);
        assert_eq!(scene.channels[31], channel("Last", 32));
    }

    #[test]
    fn maps_names_by_source_like_the_c_tool() {
        let scene = Scene::parse(SCENE).unwrap();
        let names = scene.recorded_names(8);
        let got: Vec<_> = names
            .iter()
            .map(|n| n.as_ref().map(|n| (n.name.as_str(), n.console_channel)))
            .collect();
        assert_eq!(
            got,
            [
                Some(("Kick In", 1)),
                Some(("", 2)),
                Some(("Snare", 3)),
                // Console channel 6 takes input 4.
                Some(("Keys", 6)),
                // Nothing takes input 5, and console channel 5 has input 0 (off).
                Some(("Gtr", 5)),
                Some(("Vox 1", 4)),
                // Console channel 7 has no readable source, and nothing takes input 7.
                Some(("Broken 1 RD 7", 7)),
                // Not in the scene at all.
                None,
            ]
        );
        assert_eq!(scene.recorded_names(32)[31].as_ref().unwrap().name, "Last");
    }

    #[test]
    fn refuses_files_without_channels() {
        assert_eq!(Scene::parse(""), Err(NoChannels));
        assert_eq!(
            Scene::parse("/bus/01/config \"Drums\" 1 RD"),
            Err(NoChannels)
        );
        assert_eq!(Scene::parse("\0\u{1}binary"), Err(NoChannels));
    }
}
