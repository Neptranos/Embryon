//! Capture de l'écran (en mémoire, jamais écrite sur le disque).

use anyhow::Result;

/// Description d'un écran.
#[derive(Debug, Clone, serde::Serialize)]
pub struct InfoEcran {
    /// Nom.
    pub nom: String,
    /// Largeur en pixels.
    pub largeur: u32,
    /// Hauteur.
    pub hauteur: u32,
    /// Écran principal ?
    pub principal: bool,
}

/// Image de l'écran gardée en mémoire vive, le temps de décider quoi en faire.
pub struct ImageEcran(image::DynamicImage);

impl ImageEcran {
    /// Taille en pixels.
    pub fn taille(&self) -> (u32, u32) {
        (self.0.width(), self.0.height())
    }

    /// Aperçu RGBA réduit (`l` × `h`), rapide, pour comparer deux instants.
    pub fn apercu(&self, l: u32, h: u32) -> Vec<u8> {
        self.0
            .resize_exact(l, h, image::imageops::FilterType::Nearest)
            .to_rgba8()
            .into_raw()
    }

    /// JPEG réduit pour le modèle.
    pub fn jpeg(self, max: u32, qualite: u8) -> Result<Vec<u8>> {
        crate::image_util::to_jpeg(self.0, max, qualite)
    }

    /// Pour les essais : une image RGBA quelconque.
    pub fn depuis_rgba(l: u32, h: u32, rgba: Vec<u8>) -> Option<Self> {
        image::RgbaImage::from_raw(l, h, rgba).map(|i| Self(image::DynamicImage::ImageRgba8(i)))
    }
}

/// Quel écran regarder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choix {
    /// L'écran principal de Windows.
    Principal,
    /// Le énième, à partir de 1, de gauche à droite.
    Numero(usize),
    /// Celui où Jérémie travaille : l'écran de la fenêtre la plus en avant, celles d'Embryon
    /// mises à part (il vient souvent d'y écrire). Sinon le principal.
    Travail,
}

/// Une capture, et d'où elle vient.
pub struct Vue {
    /// L'image, fenêtres privées déjà masquées.
    pub image: ImageEcran,
    /// Place de cet écran sur le bureau : x, y, largeur, hauteur (pixels physiques).
    pub zone: [i32; 4],
    /// Son numéro, à partir de 1, de gauche à droite.
    pub numero: usize,
    /// Nombre d'écrans branchés.
    pub ecrans: usize,
    /// Fenêtres privées masquées dans l'image.
    pub masquees: usize,
}

/// Capture un écran, en mémoire. Les fenêtres pour lesquelles `prive(programme, titre)` est
/// vrai y sont noircies : elles n'atteignent jamais le modèle.
#[cfg(windows)]
pub fn regarder(choix: Choix, prive: &dyn Fn(&str, &str) -> bool) -> Result<Vue> {
    use anyhow::Context;
    let ecrans = moniteurs()?;
    let n = ecrans.len();
    // Fenêtres lues avant et après : l'une d'elles peut bouger pendant la capture.
    let avant = fenetres()?;
    let principal = || {
        ecrans
            .iter()
            .position(|m| m.0.is_primary().unwrap_or(false))
            .unwrap_or(0)
    };
    let i = match choix {
        Choix::Principal => principal(),
        Choix::Numero(k) if (1..=n).contains(&k) => k - 1,
        Choix::Numero(k) => anyhow::bail!("pas d'écran {k} : il y en a {n}"),
        Choix::Travail => {
            let zones: Vec<_> = ecrans.iter().map(|e| e.1).collect();
            ecran_de_travail(&avant, &zones).unwrap_or_else(principal)
        }
    };
    let (m, zone) = &ecrans[i];
    let brute = m.capture_image().context("capture de l'écran")?;
    let apres = fenetres()?;
    let mut rgba = image::RgbaImage::from_raw(brute.width(), brute.height(), brute.into_raw())
        .ok_or_else(|| anyhow::anyhow!("capture d'écran invalide"))?;
    let masquees =
        masquer(&mut rgba, *zone, &avant, prive).max(masquer(&mut rgba, *zone, &apres, prive));
    Ok(Vue {
        image: ImageEcran(image::DynamicImage::ImageRgba8(rgba)),
        zone: *zone,
        numero: i + 1,
        ecrans: n,
        masquees,
    })
}

/// Capture d'un écran : disponible sous Windows seulement pour l'instant.
#[cfg(not(windows))]
pub fn regarder(_choix: Choix, _prive: &dyn Fn(&str, &str) -> bool) -> Result<Vue> {
    anyhow::bail!("la capture d'écran n'est disponible que sous Windows")
}

/// Les écrans et leur place, de gauche à droite.
#[cfg(windows)]
fn moniteurs() -> Result<Vec<(xcap::Monitor, [i32; 4])>> {
    use anyhow::Context;
    let mut v = Vec::new();
    for m in xcap::Monitor::all().context("liste des écrans")? {
        let z = [
            m.x()?,
            m.y()?,
            i32::try_from(m.width()?)?,
            i32::try_from(m.height()?)?,
        ];
        v.push((m, z));
    }
    if v.is_empty() {
        anyhow::bail!("aucun écran trouvé");
    }
    v.sort_by_key(|(_, z)| (z[0], z[1]));
    Ok(v)
}

/// Une fenêtre ouverte.
#[derive(Debug, Clone)]
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
struct Fenetre {
    programme: String,
    titre: String,
    zone: [i32; 4],
    active: bool,
    /// Fenêtre d'Embryon.
    a_moi: bool,
}

/// L'écran où il travaille : celui du centre de la première fenêtre titrée qui n'est pas à
/// Embryon.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn ecran_de_travail(fenetres: &[Fenetre], ecrans: &[[i32; 4]]) -> Option<usize> {
    fenetres
        .iter()
        .filter(|f| !f.a_moi && !f.titre.is_empty())
        .find_map(|f| {
            let (x, y) = (f.zone[0] + f.zone[2] / 2, f.zone[1] + f.zone[3] / 2);
            ecrans
                .iter()
                .position(|z| x >= z[0] && y >= z[1] && x < z[0] + z[2] && y < z[1] + z[3])
        })
}

/// Fenêtres visibles, de la plus haute à la plus basse.
#[cfg(windows)]
fn fenetres() -> Result<Vec<Fenetre>> {
    use anyhow::Context;
    let moi = std::process::id();
    // Sans cette liste, rien ne dit ce qui est privé : mieux vaut ne pas regarder.
    Ok(xcap::Window::all()
        .context("liste des fenêtres")?
        .into_iter()
        .filter(|w| !w.is_minimized().unwrap_or(false))
        .filter_map(|w| {
            Some(Fenetre {
                zone: [
                    w.x().ok()?,
                    w.y().ok()?,
                    w.width().ok()? as i32,
                    w.height().ok()? as i32,
                ],
                programme: w.app_name().unwrap_or_default(),
                titre: w.title().unwrap_or_default(),
                active: w.is_focused().unwrap_or(false),
                a_moi: w.pid().is_ok_and(|p| p == moi),
            })
        })
        .collect())
}

/// Noircit les fenêtres privées dans la capture d'un écran placé en `ecran`. Seule la fenêtre
/// active, si elle n'est pas privée et passe devant, reste visible par-dessus : une fenêtre
/// transparente posée devant ne doit rien dévoiler. Renvoie le nombre de fenêtres masquées.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn masquer(
    img: &mut image::RgbaImage,
    ecran: [i32; 4],
    fenetres: &[Fenetre],
    prive: &dyn Fn(&str, &str) -> bool,
) -> usize {
    let (l, h) = img.dimensions();
    if ecran[2] <= 0 || ecran[3] <= 0 {
        return 0;
    }
    // Du bureau à l'image (les tailles peuvent différer selon la mise à l'échelle).
    let (kx, ky) = (l as f64 / ecran[2] as f64, h as f64 / ecran[3] as f64);
    let place = |z: &[i32; 4]| {
        let x = |v: i32| (v - ecran[0]) as f64 * kx;
        let y = |v: i32| (v - ecran[1]) as f64 * ky;
        [
            x(z[0]).floor().clamp(0.0, l as f64) as u32,
            y(z[1]).floor().clamp(0.0, h as f64) as u32,
            x(z[0] + z[2]).ceil().clamp(0.0, l as f64) as u32,
            y(z[1] + z[3]).ceil().clamp(0.0, h as f64) as u32,
        ]
    };
    let devant = fenetres
        .iter()
        .position(|f| f.active && !prive(&f.programme, &f.titre));
    let mut n = 0;
    for (i, f) in fenetres.iter().enumerate() {
        if !prive(&f.programme, &f.titre) {
            continue;
        }
        let z = place(&f.zone);
        let garde = devant.filter(|d| *d < i).map(|d| place(&fenetres[d].zone));
        let mut touche = false;
        for y in z[1]..z[3] {
            for x in z[0]..z[2] {
                if garde.is_some_and(|g| x >= g[0] && x < g[2] && y >= g[1] && y < g[3]) {
                    continue;
                }
                img.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
                touche = true;
            }
        }
        n += usize::from(touche);
    }
    n
}

/// Fenêtre au premier plan : (programme, titre). Lecture seule.
#[cfg(windows)]
pub fn fenetre_active() -> Option<(String, String)> {
    xcap::Window::all()
        .ok()?
        .into_iter()
        .find(|w| w.is_focused().unwrap_or(false))
        .map(|w| {
            (
                w.app_name().unwrap_or_default(),
                w.title().unwrap_or_default(),
            )
        })
}

/// Première fenêtre visible sous celles d'Embryon (ordre d'empilement de Windows),
/// capturée même si elle est cachée derrière : (programme, titre, image). Une fenêtre
/// privée n'est jamais capturée : seul son nom de programme est rendu, sans image.
#[cfg(windows)]
pub fn fenetre_derriere_moi(
    prive: &dyn Fn(&str, &str) -> bool,
) -> Option<(String, String, Option<ImageEcran>)> {
    let moi = std::process::id();
    let w = xcap::Window::all().ok()?.into_iter().find(|w| {
        w.pid().map(|p| p != moi).unwrap_or(false)
            && !w.is_minimized().unwrap_or(true)
            && w.width().unwrap_or(0) >= 200
            && w.height().unwrap_or(0) >= 150
            && !w.title().unwrap_or_default().is_empty()
    })?;
    let programme = w.app_name().unwrap_or_default();
    let titre = w.title().unwrap_or_default();
    if prive(&programme, &titre) {
        return Some((programme, String::new(), None));
    }
    let image = w
        .capture_image()
        .ok()
        .map(|i| ImageEcran(image::DynamicImage::ImageRgba8(i)));
    Some((programme, titre, image))
}

/// Fenêtre sous celles d'Embryon (Windows seulement pour l'instant).
#[cfg(not(windows))]
pub fn fenetre_derriere_moi(
    _prive: &dyn Fn(&str, &str) -> bool,
) -> Option<(String, String, Option<ImageEcran>)> {
    None
}

/// Fenêtre au premier plan (Windows seulement pour l'instant).
#[cfg(not(windows))]
pub fn fenetre_active() -> Option<(String, String)> {
    None
}

/// Liste des écrans, de gauche à droite.
#[cfg(windows)]
pub fn lister() -> Vec<InfoEcran> {
    moniteurs()
        .unwrap_or_default()
        .into_iter()
        .map(|(m, _)| InfoEcran {
            nom: m
                .friendly_name()
                .or_else(|_| m.name())
                .unwrap_or_else(|_| "écran".into()),
            largeur: m.width().unwrap_or(0),
            hauteur: m.height().unwrap_or(0),
            principal: m.is_primary().unwrap_or(false),
        })
        .collect()
}

/// Liste des écrans (Windows seulement pour l'instant).
#[cfg(not(windows))]
pub fn lister() -> Vec<InfoEcran> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apercu_et_jpeg() {
        let img = ImageEcran::depuis_rgba(320, 180, vec![200; 320 * 180 * 4]).unwrap();
        assert_eq!(img.taille(), (320, 180));
        assert_eq!(img.apercu(64, 36).len(), 64 * 36 * 4);
        assert!(!img.jpeg(128, 70).unwrap().is_empty());
    }

    fn fen(programme: &str, zone: [i32; 4], active: bool) -> Fenetre {
        Fenetre {
            programme: programme.into(),
            titre: String::new(),
            zone,
            active,
            a_moi: programme == "embryon",
        }
    }

    #[test]
    fn l_ecran_ou_il_travaille() {
        let ecrans = [[-100, 0, 100, 100], [0, 0, 200, 100]];
        let mut f = vec![
            fen("embryon", [0, 0, 200, 100], true),
            fen("surcouche", [0, 0, 200, 100], false),
            fen("editeur", [-90, 0, 80, 80], false),
        ];
        assert_eq!(ecran_de_travail(&f, &ecrans), None);
        f[0].titre = "Embryon".into();
        f[2].titre = "main.rs".into();
        assert_eq!(ecran_de_travail(&f, &ecrans), Some(0));
    }

    fn noir(img: &image::RgbaImage, x: u32, y: u32) -> bool {
        img.get_pixel(x, y).0[..3] == [0, 0, 0]
    }

    #[test]
    fn les_fenetres_privees_sont_noircies() {
        let prive = |p: &str, _: &str| p == "banque";
        // Deuxième écran, à droite du premier ; image réduite de moitié.
        let ecran = [1000, 0, 200, 100];
        let neuve = || image::RgbaImage::from_pixel(100, 50, image::Rgba([255; 4]));

        // Privée derrière une fenêtre transparente quelconque : tout reste caché.
        let mut img = neuve();
        let f = [
            fen("surcouche", [1000, 0, 200, 100], false),
            fen("banque", [1100, 0, 300, 50], false),
        ];
        assert_eq!(masquer(&mut img, ecran, &f, &prive), 1);
        assert!(noir(&img, 50, 0) && noir(&img, 99, 24));
        assert!(!noir(&img, 49, 0) && !noir(&img, 50, 25));

        // La fenêtre active, devant, reste visible.
        let mut img = neuve();
        let f = [
            fen("editeur", [1100, 0, 50, 50], true),
            fen("banque", [1000, 0, 200, 100], false),
        ];
        assert_eq!(masquer(&mut img, ecran, &f, &prive), 1);
        assert!(!noir(&img, 60, 10) && noir(&img, 10, 10) && noir(&img, 80, 10));

        // Active mais derrière (la privée est toujours au premier plan) : cachée.
        let mut img = neuve();
        let f = [
            fen("banque", [1000, 0, 200, 100], false),
            fen("editeur", [1000, 0, 200, 100], true),
        ];
        masquer(&mut img, ecran, &f, &prive);
        assert!(noir(&img, 60, 10));

        // Sur un autre écran, ou entièrement couverte : rien à masquer.
        for f in [
            vec![fen("banque", [0, 0, 1000, 100], true)],
            vec![
                fen("editeur", [1000, 0, 200, 100], true),
                fen("banque", [1000, 0, 200, 100], false),
            ],
        ] {
            let mut img = neuve();
            assert_eq!(masquer(&mut img, ecran, &f, &prive), 0);
            assert!(img.pixels().all(|p| p.0 == [255; 4]));
        }
    }
}
