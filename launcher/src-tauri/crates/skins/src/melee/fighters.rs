//! Melee's fighters: what part of the body each joint is, and the objects a costume doesn't show by itself.

/// Brawl's names of the parts Melee numbers: both games are of one house, and so are their skeletons.
pub const PARTS: [&str; 54] = [
    "TopN", "TransN", "XRotN", "YRotN", "HipN", "WaistN", "LLegJA", "LLegJ", "LKneeJ", "LFootJA", "LFootJ", "RLegJA", "RLegJ", "RKneeJ",
    "RFootJA", "RFootJ", "WaistNb", "BustN", "LShoulderN", "LShoulderJA", "LShoulderJ", "LArmJ", "LHandN", "L1stNa", "L1stNb", "L2ndNa",
    "L2ndNb", "L3rdNa", "L3rdNb", "L4thNa", "L4thNb", "LThumbNa", "LThumbNb", "LHandNb", "NeckN", "HeadN", "RShoulderN", "RShoulderJA",
    "RShoulderJ", "RArmJ", "RHandN", "R1stNa", "R1stNb", "R2ndNa", "R2ndNb", "R3rdNa", "R3rdNb", "R4thNa", "R4thNb", "RThumbNa", "RThumbNb",
    "RHandNb", "ThrowN", "TransN2",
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

pub struct MeleeFighter {
    /// As in Melee's file names (`PlFxNr.dat`: Fx).
    pub code: &'static str,
    /// As in Brawl's (`FitFox00.pac`).
    pub name: &'static str,
    /// Each joint's part.
    pub joints: Vec<Option<&'static str>>,
    hidden: Vec<(&'static str, Vec<usize>)>,
    /// Objects shown with a bone of Brawl's.
    pub shown: Vec<(&'static str, As, Vec<usize>)>,
    /// Joints only Melee moves, and how far they turn about their first axis when the fighter stands.
    pub turns: Vec<(usize, f32)>,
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
    let hidden = std::iter::from_fn(|| lines.next_if(|l| l.starts_with("hide "))).filter_map(|l| l.strip_prefix("hide ")?.split_once(" /")).map(|(c, v)| (c, numbers(v))).collect();
    let turns = std::iter::from_fn(|| lines.next_if(|l| l.starts_with("turn "))).flat_map(|l| {
        let v: Vec<&str> = l.split_whitespace().skip(1).collect();
        v.chunks_exact(2).filter_map(|v| Some((v[0].parse().ok()?, v[1].parse().ok()?))).collect::<Vec<_>>()
    });
    let turns = turns.collect();
    let shown = lines.map_while(|l| {
        let (kind, rest) = l.split_once(' ')?;
        let kind = match kind {
            "show" => As::Itself,
            "fit" => As::Fitted,
            "fill" => As::Figure,
            "line" => As::Line,
            _ => return None,
        };
        rest.split_once(" /").map(|(bone, v)| (bone, kind, numbers(v)))
    });
    Some(MeleeFighter { code, name, joints, hidden, turns, shown: shown.collect() })
}
