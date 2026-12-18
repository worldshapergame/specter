//! The light of the sky from the air ([`specter_core::air`]), made beside the game's own work: the table for a sun so
//! high is made on a thread of its own and taken when it is ready, as the sun moves.

use std::sync::mpsc::{Receiver, Sender, channel};

use specter_core::air::{Air, Sky};

/// A new table is asked for where the sine of the sun's height changes by so much since the last one: about a tenth of
/// a degree (in twilight the sky changes e-fold in a degree).
const STEP: f32 = 0.0017;

pub struct Skylight {
    asking: Option<Sender<f32>>,
    answers: Receiver<Sky>,
    /// The height last asked for, and whether its table is still being made.
    asked: Option<f32>,
    waiting: bool,
    /// The latest table, and how many there were.
    pub sky: Option<Sky>,
    pub made: u32,
}

impl Default for Skylight {
    fn default() -> Self {
        let (ask, asked) = channel::<f32>();
        let (answer, answers) = channel();
        let made = std::thread::Builder::new().name("specter sky".into()).spawn(move || {
            let air = Air::new();
            while let Ok(mut height) = asked.recv() {
                // (only the latest that was asked)
                while let Ok(later) = asked.try_recv() {
                    height = later;
                }
                if answer.send(air.sky(height)).is_err() {
                    break;
                }
            }
        });
        if let Err(error) = &made {
            specter_core::say!("the sky's light from the air is not made: {error}");
        }
        Self {
            asking: made.ok().map(|_| ask),
            answers,
            asked: None,
            waiting: false,
            sky: None,
            made: 0,
        }
    }
}

impl Skylight {
    /// Takes what is ready, and asks for the sky of a sun whose height has this sine where it is not near enough to the
    /// last.
    pub fn follow(&mut self, height: f32) {
        while let Ok(sky) = self.answers.try_recv() {
            self.sky = Some(sky);
            self.made = self.made.wrapping_add(1);
            self.waiting = false;
        }
        let near = self.asked.is_some_and(|asked| (asked - height).abs() < STEP);
        if near || self.waiting {
            return;
        }
        if let Some(asking) = &self.asking
            && asking.send(height).is_ok()
        {
            self.asked = Some(height);
            self.waiting = true;
        }
    }
}
