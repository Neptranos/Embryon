//! Écrit en toutes lettres ce qu'une voix de synthèse lit mal : heures, dates, nombres,
//! unités, sigles, abréviations et petites formules.

/// Un entier en français (« quatre-vingt-dix-neuf », « deux mille vingt-six »).
pub fn en_lettres(n: u64) -> String {
    const PETITS: [&str; 17] = [
        "zéro", "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix",
        "onze", "douze", "treize", "quatorze", "quinze", "seize",
    ];
    const DIZAINES: [&str; 7] = [
        "",
        "dix",
        "vingt",
        "trente",
        "quarante",
        "cinquante",
        "soixante",
    ];
    // `suivi` : un autre nombre suit (« quatre-vingt mille », « deux cent mille »).
    fn sous_mille(n: u64, suivi: bool) -> String {
        let c = n / 100;
        let r = n % 100;
        let mut s = match c {
            0 => String::new(),
            1 => "cent".into(),
            _ => format!("{} cent", PETITS[c as usize]),
        };
        if r == 0 {
            if c > 1 && !suivi {
                s.push('s');
            }
            return s;
        }
        if c > 0 {
            s.push(' ');
        }
        s + &sous_cent(r, suivi)
    }
    fn sous_cent(n: u64, suivi: bool) -> String {
        match n {
            0..=16 => PETITS[n as usize].into(),
            17..=19 => format!("dix-{}", PETITS[(n - 10) as usize]),
            20..=69 => {
                let d = DIZAINES[(n / 10) as usize];
                match n % 10 {
                    0 => d.into(),
                    1 => format!("{d} et un"),
                    u => format!("{d}-{}", PETITS[u as usize]),
                }
            }
            71 => "soixante et onze".into(),
            70..=79 => format!("soixante-{}", sous_cent(n - 60, false)),
            80 => if suivi {
                "quatre-vingt"
            } else {
                "quatre-vingts"
            }
            .into(),
            _ => format!("quatre-vingt-{}", sous_cent(n - 80, false)),
        }
    }
    if n == 0 {
        return PETITS[0].into();
    }
    let mut mots = Vec::new();
    let mut reste = n;
    for (valeur, nom) in [(1_000_000_000, "milliard"), (1_000_000, "million")] {
        let q = reste / valeur;
        if q > 0 {
            let q_mots = if q < 1000 {
                sous_mille(q, false)
            } else {
                en_lettres(q)
            };
            mots.push(format!("{q_mots} {nom}{}", if q > 1 { "s" } else { "" }));
            reste %= valeur;
        }
    }
    match reste / 1000 {
        0 => {}
        1 => mots.push("mille".into()),
        q => mots.push(format!("{} mille", sous_mille(q, true))),
    }
    if reste % 1000 > 0 {
        mots.push(sous_mille(reste % 1000, false));
    }
    mots.join(" ")
}

const MOIS: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];

/// (écrit, dit au singulier, dit au pluriel, féminin)
const UNITES: &[(&str, &str, &str, bool)] = &[
    ("tokens/s", "token par seconde", "tokens par seconde", false),
    ("tok/s", "token par seconde", "tokens par seconde", false),
    ("t/s", "token par seconde", "tokens par seconde", false),
    ("km/h", "kilomètre-heure", "kilomètres-heure", false),
    (
        "Mo/s",
        "mégaoctet par seconde",
        "mégaoctets par seconde",
        false,
    ),
    (
        "Go/s",
        "gigaoctet par seconde",
        "gigaoctets par seconde",
        false,
    ),
    (
        "Mbit/s",
        "mégabit par seconde",
        "mégabits par seconde",
        false,
    ),
    (
        "Gbit/s",
        "gigabit par seconde",
        "gigabits par seconde",
        false,
    ),
    ("m²", "mètre carré", "mètres carrés", false),
    ("m³", "mètre cube", "mètres cubes", false),
    ("km²", "kilomètre carré", "kilomètres carrés", false),
    ("cm²", "centimètre carré", "centimètres carrés", false),
    ("°C", "degré", "degrés", false),
    ("°", "degré", "degrés", false),
    ("%", "pour cent", "pour cent", false),
    ("€", "euro", "euros", false),
    ("$", "dollar", "dollars", false),
    ("£", "livre", "livres", true),
    ("km", "kilomètre", "kilomètres", false),
    ("cm", "centimètre", "centimètres", false),
    ("mm", "millimètre", "millimètres", false),
    ("m", "mètre", "mètres", false),
    ("kg", "kilo", "kilos", false),
    ("mg", "milligramme", "milligrammes", false),
    ("g", "gramme", "grammes", false),
    ("ml", "millilitre", "millilitres", false),
    ("mL", "millilitre", "millilitres", false),
    ("cl", "centilitre", "centilitres", false),
    ("cL", "centilitre", "centilitres", false),
    ("L", "litre", "litres", false),
    ("Ko", "kilooctet", "kilooctets", false),
    ("Mo", "mégaoctet", "mégaoctets", false),
    ("Go", "gigaoctet", "gigaoctets", false),
    ("To", "téraoctet", "téraoctets", false),
    ("KB", "kilooctet", "kilooctets", false),
    ("MB", "mégaoctet", "mégaoctets", false),
    ("GB", "gigaoctet", "gigaoctets", false),
    ("TB", "téraoctet", "téraoctets", false),
    ("Hz", "hertz", "hertz", false),
    ("kHz", "kilohertz", "kilohertz", false),
    ("MHz", "mégahertz", "mégahertz", false),
    ("GHz", "gigahertz", "gigahertz", false),
    ("dB", "décibel", "décibels", false),
    ("kWh", "kilowattheure", "kilowattheures", false),
    ("kW", "kilowatt", "kilowatts", false),
    ("W", "watt", "watts", false),
    ("V", "volt", "volts", false),
    ("mA", "milliampère", "milliampères", false),
    ("min", "minute", "minutes", true),
    ("ms", "milliseconde", "millisecondes", true),
    ("s", "seconde", "secondes", true),
    ("h", "heure", "heures", true),
    ("j", "jour", "jours", false),
];

/// Noms féminins courants, pour « une minute », « vingt et une heures ».
const FEMININS: &[&str] = &[
    "heure",
    "minute",
    "seconde",
    "journée",
    "semaine",
    "année",
    "fois",
    "page",
    "phrase",
    "ligne",
    "question",
    "réponse",
    "image",
    "photo",
    "vidéo",
    "voix",
    "personne",
    "version",
    "étape",
    "chose",
    "tâche",
    "tasse",
    "cuillère",
    "cuillères",
    "pièce",
    "ville",
    "carte",
];

const ABREVIATIONS: &[(&str, &str)] = &[
    ("etc.", "et cetera"),
    ("M.", "monsieur"),
    ("Mme", "madame"),
    ("Mlle", "mademoiselle"),
    ("MM.", "messieurs"),
    ("Dr", "docteur"),
    ("Pr", "professeur"),
    ("St", "saint"),
    ("Ste", "sainte"),
    ("cf.", "voir"),
    ("env.", "environ"),
    ("ex.", "exemple"),
    ("p.", "page"),
    ("max.", "maximum"),
    ("min.", "minimum"),
    ("vs", "contre"),
    ("vs.", "contre"),
    ("c.-à-d.", "c'est-à-dire"),
    ("≈", "environ"),
    ("~", "environ"),
    ("=", "égale"),
    ("+", "plus"),
    ("−", "moins"),
    ("×", "fois"),
    ("÷", "divisé par"),
    ("≠", "différent de"),
    ("<", "inférieur à"),
    (">", "supérieur à"),
    ("≤", "inférieur ou égal à"),
    ("≥", "supérieur ou égal à"),
    ("→", ","),
    ("->", ","),
    ("&", "et"),
    ("/", "ou"),
];

/// Sigles qui se disent lettre par lettre malgré leurs voyelles.
const EPELES: &[&str] = &[
    "IA", "GPU", "CPU", "USB", "API", "URL", "SQL", "OS", "UE", "ONU", "UI", "IP", "AMD", "ID",
    "TVA", "PDG", "BD", "EDF", "SMS", "USA", "RTX", "GTX", "RX", "AI", "PC", "TV",
];

fn nom_lettre(c: char) -> &'static str {
    match c {
        'A' => "a",
        'B' => "bé",
        'C' => "cé",
        'D' => "dé",
        'E' => "eu",
        'F' => "effe",
        'G' => "gé",
        'H' => "ache",
        'I' => "i",
        'J' => "ji",
        'K' => "ka",
        'L' => "elle",
        'M' => "emme",
        'N' => "enne",
        'O' => "o",
        'P' => "pé",
        'Q' => "ku",
        'R' => "erre",
        'S' => "esse",
        'T' => "té",
        'U' => "u",
        'V' => "vé",
        'W' => "double vé",
        'X' => "ixe",
        'Y' => "i grec",
        'Z' => "zède",
        _ => "",
    }
}

fn epeler(s: &str) -> String {
    s.chars().map(nom_lettre).collect::<Vec<_>>().join(" ")
}

/// Chiffres du début de `s` (groupes de trois séparés par une espace réunis).
fn entier(s: &str) -> Option<(u64, usize, usize)> {
    let b = s.as_bytes();
    let mut i = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if i == 0 || i > 15 {
        return None;
    }
    let mut chiffres = s[..i].to_string();
    // « 12 500 », avec une espace normale, insécable ou fine.
    if i <= 3 && !chiffres.starts_with('0') {
        loop {
            let reste = &s[i..];
            let Some(e) = reste
                .chars()
                .next()
                .filter(|c| matches!(c, ' ' | '\u{a0}' | '\u{202f}'))
            else {
                break;
            };
            let apres = &reste[e.len_utf8()..];
            let n = apres.bytes().take_while(u8::is_ascii_digit).count();
            if n != 3 || chiffres.len() > 12 {
                break;
            }
            chiffres.push_str(&apres[..3]);
            i += e.len_utf8() + 3;
        }
    }
    Some((chiffres.parse().ok()?, i, chiffres.len()))
}

fn feminin(mots: String) -> String {
    if mots == "un" || mots.ends_with(" et un") {
        mots + "e"
    } else {
        mots
    }
}

fn heures(h: u64, m: Option<u64>, s: Option<u64>) -> String {
    let mut out = format!(
        "{} heure{}",
        feminin(en_lettres(h)),
        if h > 1 { "s" } else { "" }
    );
    if let Some(m) = m.filter(|m| *m > 0 || s.is_some()) {
        out.push(' ');
        out.push_str(&feminin(en_lettres(m)));
        if let Some(s) = s {
            out.push_str(&format!(
                " minute{} et {} seconde{}",
                if m > 1 { "s" } else { "" },
                feminin(en_lettres(s)),
                if s > 1 { "s" } else { "" }
            ));
        }
    }
    out
}

fn date(j: u64, m: u64, a: Option<u64>) -> Option<String> {
    let mois = MOIS.get((m as usize).checked_sub(1)?)?;
    if !(1..=31).contains(&j) {
        return None;
    }
    let jour = if j == 1 {
        "premier".into()
    } else {
        en_lettres(j)
    };
    Some(match a {
        Some(a) => format!("{jour} {mois} {}", en_lettres(a)),
        None => format!("{jour} {mois}"),
    })
}

/// Deux chiffres exactement au début de `s`, sans autre chiffre derrière.
fn deux_chiffres(s: &str, max: u64) -> Option<u64> {
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    if n != 2 {
        return None;
    }
    s[..2].parse().ok().filter(|v| *v < max)
}

/// Le mot qui suit s'arrête-t-il ici ?
fn fin_de_mot(s: &str) -> bool {
    !s.chars().next().is_some_and(char::is_alphanumeric)
}

/// Lit un nombre et ce qui s'y rattache au début de `s`. Rend le texte dit et la longueur lue.
fn nombre(s: &str) -> Option<(String, usize)> {
    let (n, mut i, nb) = entier(s)?;
    let apres = &s[i..];

    // Heures : 19h55, 19 h 55, 8h, 19:55, 19:55:30.
    if nb <= 2 && n < 25 {
        let h = apres.trim_start_matches([' ', '\u{a0}', '\u{202f}']);
        if let Some(r) = h.strip_prefix('h') {
            let m = r.trim_start_matches([' ', '\u{a0}', '\u{202f}']);
            if let Some(v) = deux_chiffres(m, 60).filter(|_| fin_de_mot(&m[2..])) {
                return Some((heures(n, Some(v), None), s.len() - m.len() + 2));
            }
            if fin_de_mot(r) {
                return Some((heures(n, None, None), s.len() - r.len()));
            }
        }
        if let Some(r) = apres.strip_prefix(':') {
            if let Some(m) = deux_chiffres(r, 60) {
                if let Some(sec) = r[2..].strip_prefix(':').and_then(|x| deux_chiffres(x, 60)) {
                    return Some((heures(n, Some(m), Some(sec)), i + 6));
                }
                return Some((heures(n, Some(m), None), i + 3));
            }
        }
    }
    // Dates : 25/12/2026, 25/12, 2026-12-25.
    if let Some(r) = apres.strip_prefix('/').filter(|_| nb <= 2) {
        if let Some((m, l, _)) = entier(r).filter(|(m, l, _)| *l <= 2 && (1..=12).contains(m)) {
            let r = &r[l..];
            if let Some((a, la, 4)) = r.strip_prefix('/').and_then(entier) {
                if let Some(d) = date(n, m, Some(a)) {
                    return Some((d, i + 1 + l + 1 + la));
                }
            }
            if l == 2 && fin_de_mot(r) && !r.starts_with('/') {
                if let Some(d) = date(n, m, None) {
                    return Some((d, i + 1 + l));
                }
            }
        }
    }
    if nb == 4 {
        if let Some((m, j)) = apres.strip_prefix('-').and_then(|r| {
            let m = deux_chiffres(r, 13)?;
            Some((m, deux_chiffres(r[2..].strip_prefix('-')?, 32)?))
        }) {
            if let Some(d) = date(j, m, Some(n)) {
                return Some((d, i + 6));
            }
        }
    }
    // Rangs : 1er, 2e, 3ème.
    for suffixe in [
        "ers", "er", "ères", "ère", "re", "ème", "eme", "e", "nd", "nde",
    ] {
        if let Some(r) = apres.strip_prefix(suffixe).filter(|r| fin_de_mot(r)) {
            return Some((rang(n, suffixe), s.len() - r.len()));
        }
    }

    let mut mots = en_lettres(n);
    let mut pluriel = n >= 2;
    // Zéros de tête (« 007 », numéro de téléphone) : chiffre à chiffre pour les zéros.
    if s.starts_with('0') && nb > 1 {
        let zeros = s.bytes().take_while(|c| *c == b'0').count().min(nb);
        mots = vec!["zéro"; zeros].join(" ");
        if n > 0 {
            mots = format!("{mots} {}", en_lettres(n));
        }
    }
    // Décimales, ou version « 1.2.3 ».
    let mut decimales = None;
    let mut reste = &s[i..];
    let points = reste
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .next()
        .unwrap_or_default()
        .trim_end_matches('.');
    if points.matches('.').count() >= 2 && !points.contains("..") {
        for p in points.split('.').skip(1) {
            mots = format!("{mots} point {}", en_lettres(p.parse().ok()?));
        }
        i += points.len();
        reste = &s[i..];
    } else if let Some(r) = reste.strip_prefix([',', '.']) {
        let l = r.bytes().take_while(u8::is_ascii_digit).count();
        if (1..=9).contains(&l) {
            decimales = Some(&r[..l]);
            i += 1 + l;
            reste = &s[i..];
        }
    }
    // Unité collée ou séparée par une espace.
    let colle = reste.trim_start_matches([' ', '\u{a0}', '\u{202f}']);
    let unite = UNITES.iter().find_map(|u| {
        let r = colle.strip_prefix(u.0)?;
        let symbole = !u.0.ends_with(char::is_alphabetic);
        (symbole || fin_de_mot(r) && !r.starts_with(['\'', '’'])).then_some((u, r.len()))
    });
    if let (Some(d), Some((&("€" | "$" | "£", _, _, _), _))) = (decimales, &unite) {
        // Prix : « douze euros cinquante ».
        if d.len() == 2 && d != "00" {
            let (u, r) = unite.expect("vérifié");
            let nom = if pluriel { u.2 } else { u.1 };
            let c = en_lettres(d.parse().ok()?);
            return Some((format!("{mots} {nom} {c}"), s.len() - r));
        }
    }
    if let Some(d) = decimales {
        let zeros = d.bytes().take_while(|c| *c == b'0').count();
        let mut dits = vec!["zéro".to_string(); zeros];
        if zeros < d.len() {
            dits.push(en_lettres(d[zeros..].parse().ok()?));
        }
        mots = format!("{mots} virgule {}", dits.join(" "));
    }
    if let Some((u, r)) = unite {
        if u.3 && decimales.is_none() {
            mots = feminin(mots);
        }
        pluriel = n >= 2;
        // « un million d'euros », « deux millions d'euros ».
        let de = if n >= 1_000_000 && n % 1_000_000 == 0 && u.0 != "%" {
            if u.1.starts_with(['a', 'e', 'i', 'o', 'u', 'h', 'é']) {
                "d'"
            } else {
                "de "
            }
        } else {
            ""
        };
        let nom = if pluriel { u.2 } else { u.1 };
        return Some((format!("{mots} {de}{nom}"), s.len() - r));
    }
    // Intervalle : 10-15, 10–15.
    if let Some(r) = reste.strip_prefix(['-', '–']) {
        if r.starts_with(|c: char| c.is_ascii_digit()) && decimales.is_none() && nb < 4 {
            return Some((format!("{mots} à"), s.len() - r.len()));
        }
    }
    let suivant = colle
        .split(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or_default();
    if decimales.is_none() && FEMININS.contains(&suivant.trim_end_matches('s')) {
        mots = feminin(mots);
    }
    Some((mots, i))
}

fn rang(n: u64, suffixe: &str) -> String {
    let s = if suffixe.ends_with('s') { "s" } else { "" };
    if n == 1 {
        return match suffixe {
            "re" | "ère" | "ères" => format!("première{s}"),
            _ => format!("premier{s}"),
        };
    }
    let m = en_lettres(n);
    let m = m.trim_end_matches('s').to_string() + if m.ends_with("trois") { "s" } else { "" };
    if let Some(b) = m.strip_suffix("cinq") {
        return format!("{b}cinquième");
    }
    if let Some(b) = m.strip_suffix("neuf") {
        return format!("{b}neuvième");
    }
    format!("{}ième", m.trim_end_matches('e'))
}

/// Petites formules LaTeX : les délimiteurs disparaissent, les commandes courantes sont dites.
fn formules(s: &str) -> String {
    if !s.contains('\\') && !s.contains('$') {
        return s.into();
    }
    let mut out = s.to_string();
    for (a, b) in [
        ("\\times", " fois "),
        ("\\cdot", " fois "),
        ("\\div", " divisé par "),
        ("\\approx", " environ "),
        ("\\leq", " inférieur ou égal à "),
        ("\\geq", " supérieur ou égal à "),
        ("\\neq", " différent de "),
        ("\\sqrt", " racine de "),
        ("\\pi", " pi "),
        ("\\left", ""),
        ("\\right", ""),
        ("\\text", ""),
        ("\\mathrm", ""),
        ("\\,", " "),
        ("\\(", ""),
        ("\\)", ""),
        ("\\[", ""),
        ("\\]", ""),
        ("\\%", "%"),
        ("^2", " au carré"),
        ("^3", " au cube"),
        ("$$", ""),
    ] {
        out = out.replace(a, b);
    }
    while let Some(i) = out.find("\\frac{") {
        let Some((a, b, fin)) = (|| {
            let a = out[i + 6..].find('}')? + i + 6;
            let r = out[a + 1..].strip_prefix('{')?;
            let b = r.find('}')?;
            Some((out[i + 6..a].to_string(), r[..b].to_string(), a + 2 + b + 1))
        })() else {
            break;
        };
        out.replace_range(i..fin, &format!("{a} sur {b}"));
    }
    // « $x$ » entoure une formule ; « 5 $ » est un prix.
    let mut net = String::new();
    let cs: Vec<char> = out.chars().collect();
    let mut dedans = false;
    for (i, &c) in cs.iter().enumerate() {
        if c == '$' {
            let avant = i.checked_sub(1).map(|j| cs[j]);
            let apres = cs.get(i + 1).copied();
            if dedans {
                dedans = false;
                continue;
            }
            let ouvre = apres.is_some_and(|a| !a.is_whitespace())
                && !avant.is_some_and(|a| a.is_alphanumeric())
                && cs[i + 1..].contains(&'$');
            if ouvre {
                dedans = true;
                continue;
            }
        }
        if matches!(c, '{' | '}' | '\\') {
            continue;
        }
        net.push(c);
    }
    net
}

/// Réécrit `texte` pour qu'il se lise à voix haute.
pub fn prononcer(texte: &str) -> String {
    let texte = formules(texte)
        .replace("n° ", "numéro ")
        .replace("n°", "numéro ")
        .replace("N° ", "numéro ");
    let mut out = String::with_capacity(texte.len() * 2);
    let mut i = 0;
    while i < texte.len() {
        let s = &texte[i..];
        let c = s.chars().next().expect("caractère");
        let avant = out.chars().last();
        let debut = !avant.is_some_and(char::is_alphanumeric);
        // Signe moins devant un nombre, en début de mot.
        if matches!(c, '-' | '−')
            && avant.is_none_or(|a| a.is_whitespace() || a == '(')
            && s[c.len_utf8()..].starts_with(|c: char| c.is_ascii_digit())
        {
            out.push_str("moins ");
            i += c.len_utf8();
            continue;
        }
        if c.is_ascii_digit() {
            if !debut && !out.ends_with(' ') {
                out.push(' ');
            }
            if let Some((mots, l)) = nombre(s) {
                out.push_str(&mots);
                i += l;
                if texte[i..].starts_with(char::is_alphanumeric) || mots.ends_with(" à") {
                    out.push(' ');
                }
                continue;
            }
            // Suite de chiffres trop longue : un par un.
            let l = s.bytes().take_while(u8::is_ascii_digit).count();
            let dits: Vec<String> = s[..l]
                .bytes()
                .map(|b| en_lettres(u64::from(b - b'0')))
                .collect();
            out.push_str(&dits.join(" "));
            i += l;
            continue;
        }
        if debut {
            // Mot entier : abréviation, ou sigle.
            let l = s.find(char::is_whitespace).unwrap_or(s.len());
            let mot = &s[..l];
            if let Some((_, dit)) = ABREVIATIONS
                .iter()
                .find(|(a, _)| mot == *a || mot.trim_end_matches([',', ';', ':', ')']) == *a)
            {
                let a = mot.trim_end_matches([',', ';', ':', ')']).len();
                if *dit == "," {
                    while out.ends_with(' ') {
                        out.pop();
                    }
                }
                out.push_str(dit);
                i += a;
                continue;
            }
            let n = s.chars().take_while(|c| c.is_ascii_uppercase()).count();
            if (2..=5).contains(&n) && !s[n..].starts_with(|c: char| c.is_lowercase()) {
                let sigle = &s[..n];
                let voyelles = sigle
                    .chars()
                    .any(|c| matches!(c, 'A' | 'E' | 'I' | 'O' | 'U'));
                if EPELES.contains(&sigle) || !voyelles && sigle != "TNT" {
                    out.push_str(&epeler(sigle));
                    i += n;
                    continue;
                }
            }
        }
        out.push(c);
        i += c.len_utf8();
    }
    out.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" ,", ",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_en_lettres() {
        for (n, m) in [
            (0, "zéro"),
            (17, "dix-sept"),
            (21, "vingt et un"),
            (71, "soixante et onze"),
            (77, "soixante-dix-sept"),
            (80, "quatre-vingts"),
            (81, "quatre-vingt-un"),
            (91, "quatre-vingt-onze"),
            (99, "quatre-vingt-dix-neuf"),
            (200, "deux cents"),
            (201, "deux cent un"),
            (1000, "mille"),
            (2026, "deux mille vingt-six"),
            (80_000, "quatre-vingt mille"),
            (200_000, "deux cent mille"),
            (1_000_000, "un million"),
            (2_500_300, "deux millions cinq cent mille trois cents"),
        ] {
            assert_eq!(en_lettres(n), m);
        }
    }

    #[test]
    fn lecture_a_voix_haute() {
        for (ecrit, dit) in [
            ("Il est 19h55.", "Il est dix-neuf heures cinquante-cinq."),
            ("à 1 h", "à une heure"),
            ("à 21 h 05,", "à vingt et une heures cinq,"),
            ("08:00", "huit heures"),
            (
                "le 25/12/2026",
                "le vingt-cinq décembre deux mille vingt-six",
            ),
            ("le 2027-01-01", "le premier janvier deux mille vingt-sept"),
            ("le 1er mai", "le premier mai"),
            ("la 2e et la 9ème", "la deuxième et la neuvième"),
            (
                "le 3e, le 5e et le 80e",
                "le troisième, le cinquième et le quatre-vingtième",
            ),
            ("3,14", "trois virgule quatorze"),
            ("0,05 %", "zéro virgule zéro cinq pour cent"),
            ("12,50 €", "douze euros cinquante"),
            ("1 500 €", "mille cinq cents euros"),
            ("2000000 €", "deux millions d'euros"),
            ("-5 °C", "moins cinq degrés"),
            ("47 t/s", "quarante-sept tokens par seconde"),
            ("16 Go de RAM", "seize gigaoctets de RAM"),
            ("1 min", "une minute"),
            ("21 pages", "vingt et une pages"),
            ("10-15 min", "dix à quinze minutes"),
            ("version 1.2.3.", "version un point deux point trois."),
            (
                "06 12 34 56 78",
                "zéro six douze trente-quatre cinquante-six soixante-dix-huit",
            ),
            ("l'IA et le GPU", "l'i a et le gé pé u"),
            ("RX 6900 XT", "erre ixe six mille neuf cents ixe té"),
            ("M. Dupont, n° 3", "monsieur Dupont, numéro trois"),
            (
                "$90 \\times 0,5$",
                "quatre-vingt-dix fois zéro virgule cinq",
            ),
            ("2 + 2 = 4", "deux plus deux égale quatre"),
            ("C'est fini.", "C'est fini."),
            ("Tu as 5 $ ?", "Tu as cinq dollars ?"),
            ("Et 3 m'ont plu", "Et trois m'ont plu"),
        ] {
            assert_eq!(prononcer(ecrit), dit, "{ecrit}");
        }
    }
}
