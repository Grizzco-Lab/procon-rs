//! Whose controller and sound go with the video input
//!
//! A lab may serve two setups: a console through a capture card, its
//! controller through `procon-proxy` and its sound the card's, and a software
//! console (`frames:<path>`), its controller through its own `emu_proxy` and
//! its sound the monitor of its own sink. The Studio's input picks the
//! [`Route`]: a software console's input the `[video] console_*` keys, every
//! other input `[proxy]` and `[video] audio_input`. A console key left out
//! falls back to the general one, so a config without them routes every input
//! alike. The Studio switches the link, the replay port and the sound with
//! the input ([`crate::studio::Studio`]'s `SetVideoInput`).

use crate::config::{RemoteProxyConfig, VideoConfig};
use crate::studio::frame_socket;

/// Where an input's controller and sound come through
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    /// `host:port` of the controller's frame stream
    pub address: String,
    /// `host:port` of the replay port
    pub replay_address: String,
    /// PulseAudio source of the sound, "" for none
    pub audio_input: String,
}

/// The routes of a software console's inputs and of every other input
#[derive(Clone, Debug)]
pub struct Routes {
    console: Route,
    other: Route,
}

impl Routes {
    pub fn new(proxy: &RemoteProxyConfig, video: &VideoConfig) -> Self {
        let other = Route {
            address: proxy.address.clone(),
            replay_address: proxy.replay_address.clone(),
            audio_input: video.audio_input.clone(),
        };
        let or = |key: &Option<String>, general: &str| key.as_deref().unwrap_or(general).into();
        let console = Route {
            address: or(&video.console_address, &other.address),
            replay_address: or(&video.console_replay_address, &other.replay_address),
            audio_input: or(&video.console_audio_input, &other.audio_input),
        };
        Self { console, other }
    }

    /// The route of `input` (none: no input)
    pub fn of(&self, input: Option<&str>) -> &Route {
        match input.and_then(frame_socket::socket_path) {
            Some(_) => &self.console,
            None => &self.other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(console: &str) -> VideoConfig {
        toml::from_str(&format!(
            r#"
            input = ""
            fps = 60
            v4l2_args = []
            record_height = 720
            record_fps = 30
            encoder = []
            extension = "mkv"
            preview_height = 720
            preview_fps = 30
            preview_encoder = []
            audio_input = "card"
            audio_offset_ms = 0
            {console}
            "#
        ))
        .unwrap()
    }

    fn proxy() -> RemoteProxyConfig {
        RemoteProxyConfig {
            address: String::from("pi:7331"),
            replay_address: String::from("pi:7332"),
        }
    }

    const CARD: [Option<&str>; 4] = [
        None,
        Some("/dev/video0"),
        Some("screen"),
        Some("/videos/a.mkv"),
    ];
    const CONSOLE: Option<&str> = Some("frames:/run/console.sock");

    #[test]
    fn a_console_input_takes_the_console_keys() {
        let routes = Routes::new(
            &proxy(),
            &video(
                r#"
                console_address = "127.0.0.1:7397"
                console_replay_address = "127.0.0.1:7398"
                console_audio_input = "console.monitor"
                "#,
            ),
        );
        let card = Route {
            address: String::from("pi:7331"),
            replay_address: String::from("pi:7332"),
            audio_input: String::from("card"),
        };
        for input in CARD {
            assert_eq!(*routes.of(input), card, "{input:?}");
        }
        assert_eq!(
            *routes.of(CONSOLE),
            Route {
                address: String::from("127.0.0.1:7397"),
                replay_address: String::from("127.0.0.1:7398"),
                audio_input: String::from("console.monitor"),
            }
        );
    }

    #[test]
    fn a_console_key_left_out_is_the_general_one() {
        // A config of before: every input alike
        let routes = Routes::new(&proxy(), &video(""));
        assert_eq!(routes.of(CONSOLE), routes.of(None));

        // Each key on its own; "" is no sound, not the general source
        let routes = Routes::new(
            &proxy(),
            &video(
                r#"
                console_replay_address = "127.0.0.1:7398"
                console_audio_input = ""
                "#,
            ),
        );
        let console = routes.of(CONSOLE);
        assert_eq!(console.address, "pi:7331");
        assert_eq!(console.replay_address, "127.0.0.1:7398");
        assert_eq!(console.audio_input, "");
    }
}
