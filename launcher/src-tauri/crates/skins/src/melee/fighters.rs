//! Melee's fighters: what part of the body each joint is, and the objects a costume doesn't show by itself.

/// Brawl's names of the parts Melee numbers: both games are of one house, and so are their skeletons.
pub const PARTS: [&str; 54] = [
    "TopN", "TransN", "XRotN", "YRotN", "HipN", "WaistN", "LLegJA", "LLegJ", "LKneeJ", "LFootJA", "LFootJ", "RLegJA", "RLegJ", "RKneeJ",
    "RFootJA", "RFootJ", "WaistNb", "BustN", "LShoulderN", "LShoulderJA", "LShoulderJ", "LArmJ", "LHandN", "L1stNa", "L1stNb", "L2ndNa",
    "L2ndNb", "L3rdNa", "L3rdNb", "L4thNa", "L4thNb", "LHaveN", "LThumbNa", "LThumbNb", "NeckN", "HeadN", "RShoulderN", "RShoulderJA",
    "RShoulderJ", "RArmJ", "RHandN", "R1stNa", "R1stNb", "R2ndNa", "R2ndNb", "R3rdNa", "R3rdNb", "R4thNa", "R4thNb", "RHaveN", "RThumbNa",
    "RThumbNb", "ThrowN", "TransN2",
];

/// How an object is drawn that one of Brawl's bones shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum As {
    Itself,
    /// As large as Brawl's own, which its animations make larger: Samus's ball, Yoshi's egg.
    Fitted,
    /// Mr. Game & Watch's two flat layers: him, and the line around him.
    Figure,
    Line,
}

/// A piece of a prop: on which bone of Project+'s model it goes, and how.
pub struct Piece {
    /// Its joints, as the figure and as the line; none: every joint there is.
    pub joints: Option<[usize; 2]>,
    pub bone: &'static str,
    /// It goes by where it stands in Melee's model; else by its joint's own axes.
    pub stands: bool,
    /// From there to the bone's axes.
    pub to: [f32; 12],
}

/// What a fighter holds or throws that Project+ has in the costume's file, and Melee in the fighter's own (`PlGw.dat`).
pub struct PropOf {
    /// Its number in Melee's file.
    pub number: usize,
    /// Project+'s model of it; `-`: it is part of the body's.
    pub model: &'static str,
    /// Of Melee's own one: a skin with that has nothing of its own there.
    pub print: u32,
    pub pieces: Vec<Piece>,
    /// Other models of Project+'s it takes the place of, whole, each on one bone: food Melee doesn't have.
    pub also: Vec<(&'static str, &'static str)>,
}

pub struct MeleeFighter {
    /// As in Melee's file names (`PlFxNr.dat`: Fx).
    pub code: &'static str,
    /// As in Brawl's (`FitFox00.pac`).
    pub name: &'static str,
    /// Each joint's part.
    pub joints: Vec<Option<&'static str>>,
    /// Tails, capes, skirts, hair: each one's joints from the body out, and the bones that swing them.
    pub swings: Vec<Vec<(usize, &'static str)>>,
    hidden: Vec<(&'static str, Vec<usize>)>,
    /// Objects shown with a bone of Brawl's.
    pub shown: Vec<(&'static str, As, Vec<usize>)>,
    /// Joints only Melee moves, and how far they turn about their first axis when the fighter stands.
    pub turns: Vec<(usize, f32)>,
    pub props: Vec<PropOf>,
}

impl MeleeFighter {
    /// The objects not shown: of the costume of that colour (`Nr`), or of the one with as many objects.
    pub fn hidden(&self, colour: &str, objects: usize) -> &[usize] {
        let most = |v: &[usize]| v.iter().max().map_or(0, |m| m + 1);
        let own = self.hidden.iter().find(|(c, _)| *c == "*" || *c == colour);
        let fits = own.filter(|(c, v)| *c == "*" || most(v) <= objects);
        fits.or_else(|| self.hidden.iter().filter(|(_, v)| most(v) <= objects).max_by_key(|(_, v)| most(v))).map_or(&[], |(_, v)| v)
    }
}

/// The fighter of a file named as Melee names its costumes, and the costume's colour: modders add their own words
/// (`PlPeNr Jessie Peach.dat.dat`, `MyPlFxRe.dat`).
pub fn of_file(path: &str) -> Option<(MeleeFighter, String)> {
    let name = path.rsplit(['/', '\\']).next()?;
    if !name.to_lowercase().ends_with(".dat") {
        return None;
    }
    (0..name.len()).find_map(|i| {
        let word = name.get(i..i + 6)?;
        let (code, colour) = (word.strip_prefix("Pl")?.get(..2)?, word.get(4..)?);
        let is_colour = colour.chars().next()?.is_ascii_uppercase() && colour.chars().nth(1)?.is_ascii_lowercase();
        is_colour.then(|| by_code(code)).flatten().map(|f| (f, colour.to_owned()))
    })
}

pub fn by_code(code: &str) -> Option<MeleeFighter> {
    let mut lines = include_str!("tables.txt").lines();
    let (code, name) = lines.by_ref().find_map(|l| l.strip_prefix("fighter ")?.split_once(' ').filter(|(c, _)| *c == code))?;
    let numbers = |s: &str| s.split_whitespace().filter_map(|n| n.parse().ok()).collect::<Vec<usize>>();
    // (A number of Melee's own, or Brawl's name where Melee's table says something else.)
    let joints = lines.next()?.strip_prefix("joints ")?.split_whitespace().map(|p| p.parse::<usize>().map_or(Some(p).filter(|p| *p != "-"), |n| PARTS.get(n).copied())).collect();
    let mut lines = lines.peekable();
    let swings = std::iter::from_fn(|| lines.next_if(|l| l.starts_with("swing "))).map(|l| {
        let words: Vec<&'static str> = l.split_whitespace().skip(1).collect();
        words.chunks_exact(2).filter_map(|w| Some((w[0].parse().ok()?, w[1]))).collect()
    });
    let swings = swings.collect();
    let hidden = std::iter::from_fn(|| lines.next_if(|l| l.starts_with("hide "))).filter_map(|l| l.strip_prefix("hide ")?.split_once(" /")).map(|(c, v)| (c, numbers(v))).collect();
    let turns = std::iter::from_fn(|| lines.next_if(|l| l.starts_with("turn "))).flat_map(|l| {
        let v: Vec<&str> = l.split_whitespace().skip(1).collect();
        v.chunks_exact(2).filter_map(|v| Some((v[0].parse().ok()?, v[1].parse().ok()?))).collect::<Vec<_>>()
    });
    let turns = turns.collect();
    let kinds = [("show ", As::Itself), ("fit ", As::Fitted), ("fill ", As::Figure), ("line ", As::Line)];
    let kind_of = |l: &str| kinds.iter().find_map(|(word, kind)| Some((*kind, l.strip_prefix(word)?.len())));
    let shown = std::iter::from_fn(|| lines.next_if(|l| kind_of(l).is_some())).filter_map(|l| {
        let (kind, rest) = kind_of(l)?;
        l[l.len() - rest..].split_once(" /").map(|(bone, v)| (bone, kind, numbers(v)))
    });
    let shown = shown.collect();
    let mut props: Vec<PropOf> = Vec::new();
    for l in lines {
        let words: Vec<&'static str> = l.split_whitespace().collect();
        match (words[..].split_first()?, props.last_mut()) {
            ((&"prop", [number, model, print]), _) => {
                props.push(PropOf { number: number.parse().ok()?, model, print: u32::from_str_radix(print, 16).ok()?, pieces: Vec::new(), also: Vec::new() });
            }
            ((&"on", [figure, line, bone, rest @ ..]), Some(prop)) => {
                let stands = rest.first() == Some(&"stands");
                let to: Vec<f32> = rest.iter().skip(usize::from(stands)).filter_map(|n| n.parse().ok()).collect();
                let to = to.try_into().unwrap_or([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
                prop.pieces.push(Piece { joints: figure.parse().ok().zip(line.parse().ok()).map(|(f, l)| [f, l]), bone, stands, to });
            }
            ((&"also", [model, bone]), Some(prop)) => prop.also.push((model, bone)),
            _ => break,
        }
    }
    Some(MeleeFighter { code, name, joints, swings, hidden, turns, shown, props })
}
