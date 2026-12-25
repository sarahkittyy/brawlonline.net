//! How each fighter stands for its pictures: the camera, the lights, the bones and what each picture shows. The files
//! in `poses/` are costume-renderer's, made of CSProject's scenes (CREDITS.md); its docs/poses.md says what each line
//! means. A `prop` line (Snake's weapons, Sheik's needles) is passed over: its meshes are not ours to ship.

use crate::vec3::{Matrix, Vec3};

macro_rules! poses {
    ($($name:literal)*) => {
        const POSES: &[(&str, &str)] = &[$(($name, include_str!(concat!("../poses/", $name, ".pose")))),*];
    };
}
poses! {
    "captain" "dedede" "diddy" "donkey" "falco" "fox" "gamewatch" "ganon-beast" "ganon" "gkoopa" "ike" "kirby" "knuckles"
    "koopa" "link" "lucario" "lucas" "luigi" "mario-doctor" "mario" "marth" "metaknight" "mewtwo" "ness" "peach"
    "pikachu" "pikmin" "pit" "pokefushigisou" "pokelizardon" "poketrainer" "pokezenigame" "popo" "purin" "robot" "roy"
    "samus-fusion" "samus" "sheik" "snake" "sonic" "szerosuit" "toonlink" "wario" "warioman" "wolf-retro" "wolf" "yoshi"
    "zelda"
}

#[derive(Debug, Clone)]
pub struct Light {
    /// Towards it.
    pub to: Vec3,
    pub colour: [f32; 3],
    /// How wide it is.
    pub angle: f32,
    pub shine: f32,
    pub casts_shadow: bool,
}

#[derive(Debug, Clone)]
pub struct PoseBone {
    pub name: String,
    pub turn: [f32; 9],
    pub shift: Vec3,
}

#[derive(Debug, Clone)]
pub struct Paint {
    pub material: String,
    pub colour: [f32; 3],
    pub shift: Vec3,
}

#[derive(Debug, Clone)]
pub struct Look {
    pub material: String,
    pub layer: usize,
    pub scale: [f32; 2],
    pub shift: [f32; 2],
}

#[derive(Debug, Clone)]
pub struct Face {
    pub normal: String,
    pub posed: String,
}

/// One model of the scene: most fighters are one.
#[derive(Debug, Clone, Default)]
pub struct Actor {
    pub placement: Matrix,
    pub head_bone: String,
    pub nth: usize,
    pub bones: Vec<PoseBone>,
    pub hide: Vec<String>,
    pub omit: Vec<String>,
    pub know: Vec<String>,
    pub loose: Vec<String>,
    pub paints: Vec<Paint>,
    pub looks: Vec<Look>,
    pub faces: Vec<Face>,
}

/// Left, top, right and bottom.
pub type Edges = [f32; 4];

#[derive(Debug, Clone, Default)]
pub struct Pose {
    pub width: f32,
    pub height: f32,
    pub camera: Matrix,
    pub focal: f32,
    pub ambient: f32,
    pub csp: Edges,
    pub bp: Edges,
    pub stc: Edges,
    pub usual_body: Edges,
    pub usual_head: Edges,
    pub lights: Vec<Light>,
    pub actors: Vec<Actor>,
    /// Lines to use on top when a skin has a material: the pose's name, the material.
    pub others: Vec<(String, String)>,
}

/// The numbers a line has, zero for those it hasn't.
fn floats<const N: usize>(words: &[&str]) -> [f32; N] {
    std::array::from_fn(|i| words.get(i).and_then(|w| w.parse().ok()).unwrap_or(0.0))
}

fn part<const N: usize>(v: &[f32], from: usize) -> [f32; N] {
    std::array::from_fn(|i| v[from + i])
}

impl Actor {
    fn read_line(&mut self, key: &str, name: &str, rest: &[&str]) {
        let own = name.to_owned();
        match key {
            "model" => {
                let words: Vec<&str> = std::iter::once(name).chain(rest.iter().copied()).collect();
                self.placement = floats(&words);
            }
            "head" => self.head_bone = own,
            "nth" => self.nth = name.parse().unwrap_or(0),
            "know" => self.know.push(own),
            "hide" => self.hide.push(own),
            "loose" => self.loose.push(own),
            "omit" => self.omit.push(own),
            "paint" => {
                let v: [f32; 6] = floats(rest);
                self.paints.push(Paint { material: own, colour: part(&v, 0), shift: part(&v, 3).into() });
            }
            "look" => {
                let v: [f32; 5] = floats(rest);
                self.looks.push(Look { material: own, layer: v[0] as usize, scale: part(&v, 1), shift: part(&v, 3) });
            }
            "face" => self.faces.extend(rest.first().map(|posed| Face { normal: own, posed: (*posed).to_owned() })),
            "bone" => {
                let v: [f32; 12] = floats(rest);
                let bone = PoseBone { name: own, turn: part(&v, 0), shift: part(&v, 9).into() };
                match self.bones.iter_mut().find(|b| b.name == name) {
                    Some(b) => *b = bone,
                    None => self.bones.push(bone),
                }
            }
            _ => {}
        }
    }
}

impl Pose {
    /// The pose of the fighter whose files are `Fit<name>`.
    pub fn of(name: &str) -> Option<Pose> {
        let mut pose = Pose { actors: vec![Actor::default()], ..Pose::default() };
        pose.read(&name.to_lowercase()).then_some(pose)
    }

    /// Reads a pose's lines on top of the ones there are. False: there is none of that name.
    pub fn read(&mut self, name: &str) -> bool {
        let Some((_, text)) = POSES.iter().find(|p| p.0 == name) else { return false };
        let mut actor = 0;
        for line in text.lines() {
            let words: Vec<&str> = line.split_whitespace().collect();
            let [key, values @ ..] = &words[..] else { continue };
            let [first, rest @ ..] = values else { continue };
            match *key {
                "size" => [self.width, self.height] = floats(values),
                "camera" => {
                    let v: [f32; 13] = floats(values);
                    self.camera = part(&v, 0);
                    self.focal = v[12];
                }
                "ambient" => [self.ambient] = floats(values),
                "light" => {
                    let v: [f32; 9] = floats(values);
                    self.lights.push(Light {
                        to: part(&v, 0).into(),
                        colour: part(&v, 3),
                        angle: v[6],
                        shine: v[7],
                        casts_shadow: v[8] > 0.0,
                    });
                }
                "crop" => {
                    *match *first {
                        "csp" => &mut self.csp,
                        "bp" => &mut self.bp,
                        _ => &mut self.stc,
                    } = floats(rest);
                }
                "usual" => *(if *first == "head" { &mut self.usual_head } else { &mut self.usual_body }) = floats(rest),
                "other" => self.others.extend(rest.first().map(|m| (first.trim_end_matches(".pose").to_owned(), (*m).to_owned()))),
                "actor" => {
                    self.actors.push(Actor::default());
                    actor = self.actors.len() - 1;
                }
                _ => self.actors[actor].read_line(key, first, rest),
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pose_can_be_drawn_with() {
        for (name, _) in POSES {
            let mut pose = Pose::of(name).unwrap();
            // (One that is read on top of another has only what differs.)
            if let Some((of, _)) = name.split_once('-') {
                pose = Pose::of(of).unwrap();
                assert!(pose.others.iter().any(|(other, _)| other == name), "{name} is nobody's");
                assert!(pose.read(name));
            }
            assert!(pose.width > 0.0 && pose.height > 0.0 && pose.focal > 0.0, "{name}");
            assert!((1..=4).contains(&pose.lights.len()), "{name}");
            for of in [pose.csp, pose.bp, pose.stc, pose.usual_body, pose.usual_head] {
                assert!(of[2] > of[0] && of[3] > of[1], "{name}: {of:?}");
            }
            // (Zero Suit Samus's second model has no bones to pose.)
            assert!(pose.actors.iter().all(|a| a.placement != [0.0; 12]) && !pose.actors[0].bones.is_empty(), "{name}");
        }
        assert!(Pose::of("FitMario").is_none());
    }
}
