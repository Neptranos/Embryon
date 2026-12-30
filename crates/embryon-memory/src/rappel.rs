//! Rappel : quels souvenirs et quels extraits servent vraiment à ce message ?
//!
//! Deux recherches se complètent : par le sens (vecteurs) et par les mots. Les mots
//! seuls trompent (« le », « faire » et « peux » sont partout) : on ne garde un résultat
//! que s'il contient une bonne part des mots **qui comptent**, un mot rare pesant plus
//! qu'un mot courant. Les deux classements sont ensuite fusionnés par rang.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::params;

use crate::store::{ChunkHit, Memory, MemoryItem, MemoryKind};

/// Part minimale (en poids) des mots utiles du message présents dans un résultat.
const COUVERTURE_MIN: f64 = 0.35;

/// Mots trop courants pour dire de quoi on parle (sans accents).
const VIDES: &[&str] = &[
    "alors",
    "apres",
    "aussi",
    "autre",
    "avait",
    "avant",
    "avec",
    "avoir",
    "bien",
    "bonjour",
    "bonsoir",
    "bon",
    "car",
    "ceci",
    "cela",
    "celle",
    "celui",
    "ces",
    "cet",
    "cette",
    "ceux",
    "chez",
    "chose",
    "comme",
    "comment",
    "combien",
    "contre",
    "dans",
    "deja",
    "depuis",
    "des",
    "dire",
    "dis",
    "dois",
    "doit",
    "donc",
    "donne",
    "dont",
    "elle",
    "elles",
    "encore",
    "entre",
    "est",
    "etait",
    "etes",
    "etre",
    "faire",
    "fais",
    "fait",
    "faut",
    "font",
    "ici",
    "ils",
    "jai",
    "jamais",
    "juste",
    "les",
    "leur",
    "leurs",
    "lui",
    "mais",
    "meme",
    "mes",
    "merci",
    "moi",
    "moins",
    "mon",
    "nos",
    "notre",
    "nous",
    "oui",
    "non",
    "ont",
    "oublie",
    "par",
    "parce",
    "parle",
    "pas",
    "pendant",
    "peu",
    "peut",
    "peux",
    "plus",
    "plutot",
    "pour",
    "pourquoi",
    "pourrais",
    "puis",
    "quand",
    "que",
    "quel",
    "quelle",
    "quelles",
    "quels",
    "qui",
    "quoi",
    "rappelle",
    "rien",
    "sais",
    "salut",
    "sans",
    "sera",
    "ses",
    "seulement",
    "sinon",
    "soit",
    "son",
    "sont",
    "sous",
    "souviens",
    "suis",
    "sur",
    "tant",
    "tes",
    "toi",
    "ton",
    "toujours",
    "tous",
    "tout",
    "toute",
    "toutes",
    "tres",
    "trop",
    "une",
    "vais",
    "vas",
    "vers",
    "veut",
    "veux",
    "voici",
    "voila",
    "voir",
    "vois",
    "vos",
    "votre",
    "vous",
    "vraiment",
];

/// Débuts des mots qui disent de quoi parle un texte (sans accents ni terminaisons, pour
/// que « préférée » retrouve « préfère », et « allergique » « allergie »).
fn mots_utiles(texte: &str) -> Vec<String> {
    let simple: String = texte
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect();
    let mut v: Vec<String> = Vec::new();
    for m in simple.split(|c: char| !c.is_alphanumeric()) {
        let n = m.chars().count();
        if n < 3 || VIDES.contains(&m) {
            continue;
        }
        // Les terminaisons des mots longs le sont aussi : -ique, -ement, -ation…
        let garde = match n {
            0..6 => n,
            6..9 => n - 2,
            _ => (n - 4).max(6),
        };
        let debut: String = m.chars().take(garde).collect();
        if !v.contains(&debut) {
            v.push(debut);
        }
        if v.len() >= 24 {
            break;
        }
    }
    v
}

/// Fusionne deux classements : ce que les deux trouvent passe devant.
fn fusionner(par_le_sens: &[i64], par_les_mots: &[i64]) -> Vec<(i64, f64)> {
    let mut notes: HashMap<i64, f64> = HashMap::new();
    for liste in [par_le_sens, par_les_mots] {
        for (rang, id) in liste.iter().enumerate() {
            *notes.entry(*id).or_default() += 1.0 / (10.0 + rang as f64);
        }
    }
    let mut v: Vec<(i64, f64)> = notes.into_iter().collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

/// Âge en jours d'une date RFC 3339.
fn age_jours(date: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(date)
        .map(|d| (chrono::Utc::now() - d.to_utc()).num_days())
        .unwrap_or(0)
}

impl Memory {
    /// Identifiants des lignes qui contiennent assez de mots utiles, les meilleures d'abord.
    /// `table` est un des deux index plein texte.
    fn par_les_mots(&self, table: &str, question: &str, k: usize) -> Result<Vec<i64>> {
        debug_assert!(["souvenirs_fts", "morceaux_fts"].contains(&table));
        let mots = mots_utiles(question);
        if mots.is_empty() {
            return Ok(Vec::new());
        }
        let total: i64 =
            self.conn
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?;
        let mut st = self.conn.prepare(&format!(
            "SELECT rowid FROM {table} WHERE {table} MATCH ?1 LIMIT 2000"
        ))?;
        let mut notes: HashMap<i64, f64> = HashMap::new();
        let mut poids_total = 0.0;
        for m in &mots {
            let ids: Vec<i64> = st
                .query_map([format!("\"{m}\"*")], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let poids = (1.0 + (total as f64 + 1.0) / (ids.len() as f64 + 1.0)).ln();
            // Un mot jamais rencontré ne prouve rien contre les autres : il compte moins.
            poids_total += if ids.is_empty() { poids / 3.0 } else { poids };
            for id in ids {
                *notes.entry(id).or_default() += poids;
            }
        }
        let mut v: Vec<(i64, f64)> = notes
            .into_iter()
            .filter(|(_, n)| *n / poids_total >= COUVERTURE_MIN)
            .collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)));
        Ok(v.into_iter().take(k).map(|x| x.0).collect())
    }

    /// Souvenirs utiles à ce message. `vecteur` : le message, pour la recherche par le sens.
    pub fn rappeler(
        &self,
        message: &str,
        vecteur: Option<&[f32]>,
        k: usize,
        distance_max: f64,
    ) -> Result<Vec<MemoryItem>> {
        let sens: Vec<i64> = match vecteur {
            Some(v) => self
                .search_by_embedding(v, k * 2)?
                .into_iter()
                .filter(|(_, d)| *d <= distance_max)
                .map(|(m, _)| m.id)
                .collect(),
            None => Vec::new(),
        };
        let mots = self.par_les_mots("souvenirs_fts", message, k * 2)?;
        let mut v = Vec::new();
        for (id, note) in fusionner(&sens, &mots) {
            let Some(m) = self.souvenir(id)? else {
                continue;
            };
            let mut note = note + 0.004 * m.importance as f64;
            // Une humeur passe : celle du mois dernier ne dit rien d'aujourd'hui.
            if m.kind == MemoryKind::Humeur && age_jours(&m.created_at) > 7 {
                note *= 0.4;
            }
            // Un rendez-vous passé laisse la place, mais répond encore à une question sur lui.
            if m.passe() {
                note *= 0.4;
            }
            v.push((note, m));
        }
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        let v: Vec<MemoryItem> = v.into_iter().take(k).map(|x| x.1).collect();
        self.touch(v.iter().map(|m| m.id))?;
        Ok(v)
    }

    /// Extraits de documents utiles à cette question.
    pub fn rappeler_extraits(
        &self,
        question: &str,
        vecteur: Option<&[f32]>,
        k: usize,
        distance_max: f64,
    ) -> Result<Vec<ChunkHit>> {
        let sens: Vec<ChunkHit> = match vecteur {
            Some(v) => self
                .search_chunks_by_embedding(v, k * 3)?
                .into_iter()
                .filter(|h| h.distance.unwrap_or(0.0) <= distance_max)
                .collect(),
            None => Vec::new(),
        };
        let mots = self.par_les_mots("morceaux_fts", question, k * 3)?;
        let ids: Vec<i64> = sens.iter().map(|h| h.id).collect();
        let mut v = Vec::new();
        for (id, _) in fusionner(&ids, &mots).into_iter().take(k) {
            match sens.iter().find(|h| h.id == id) {
                Some(h) => v.push(h.clone()),
                None => v.extend(self.extrait(id)?),
            }
        }
        Ok(v)
    }

    // ------------------------------------------------------------ entretien des souvenirs

    /// Souvenirs pas encore comparés aux autres.
    pub fn a_consolider(&self, limite: i64) -> Result<Vec<MemoryItem>> {
        let mut st = self
            .conn
            .prepare("SELECT id FROM souvenirs WHERE consolide = 0 ORDER BY id LIMIT ?1")?;
        let ids: Vec<i64> = st
            .query_map([limite], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut v = Vec::new();
        for id in ids {
            v.extend(self.souvenir(id)?);
        }
        Ok(v)
    }

    /// Note qu'un souvenir a été comparé aux autres.
    pub fn consolide(&self, id: i64) -> Result<()> {
        self.conn
            .execute("UPDATE souvenirs SET consolide = 1 WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Réécrit un souvenir (sa date ne change pas).
    pub fn reecrire(&self, id: i64, contenu: &str, vecteur: Option<&[f32]>) -> Result<()> {
        self.conn.execute(
            "UPDATE souvenirs SET contenu = ?2 WHERE id = ?1",
            params![id, contenu.trim()],
        )?;
        if let Some(v) = vecteur {
            self.set_memory_embedding(id, v)?;
        }
        Ok(())
    }

    /// Dernier jour utile d'un souvenir, ou aucun.
    pub fn valable_jusqua(&self, id: i64, jour: Option<chrono::NaiveDate>) -> Result<()> {
        self.conn.execute(
            "UPDATE souvenirs SET jusqua = ?2 WHERE id = ?1",
            params![id, jour.map(|j| j.to_string())],
        )?;
        Ok(())
    }

    /// Range un souvenir dépassé dans les archives : il n'est plus rappelé, mais rien
    /// n'est perdu.
    pub fn archiver(&self, id: i64, raison: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO souvenirs_archives (genre, contenu, importance, cree, archive, raison)
             SELECT genre, contenu, importance, cree, ?2, ?3 FROM souvenirs WHERE id = ?1",
            params![id, chrono::Local::now().to_rfc3339(), raison],
        )?;
        self.delete_memory(id)?;
        Ok(())
    }

    /// Souvenirs archivés : (contenu, raison), les derniers d'abord.
    pub fn archives(&self, limite: i64) -> Result<Vec<(String, String)>> {
        let mut st = self
            .conn
            .prepare("SELECT contenu, raison FROM souvenirs_archives ORDER BY id DESC LIMIT ?1")?;
        let v = st
            .query_map([limite], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Archive les humeurs passagères de plus de `jours` jours. Rend leur nombre.
    pub fn oublier_humeurs(&self, jours: i64) -> Result<usize> {
        let mut st = self
            .conn
            .prepare("SELECT id, cree FROM souvenirs WHERE genre = 'humeur' AND importance < 4")?;
        let v: Vec<(i64, String)> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let vieux: Vec<i64> = v
            .into_iter()
            .filter(|(_, d)| age_jours(d) > jours)
            .map(|x| x.0)
            .collect();
        for id in &vieux {
            self.archiver(*id, "humeur passée")?;
        }
        Ok(vieux.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{KdfParams, Vault};

    fn memoire() -> (tempfile::TempDir, Memory) {
        let d = tempfile::tempdir().unwrap();
        let (v, _) =
            Vault::create(d.path(), "mot de passe", KdfParams::insecure_for_tests()).unwrap();
        let m = Memory::open(&v).unwrap();
        (d, m)
    }

    fn textes(v: Vec<MemoryItem>) -> Vec<String> {
        v.into_iter().map(|m| m.content).collect()
    }

    #[test]
    fn un_rendez_vous_passe_laisse_la_place() {
        let (_d, m) = memoire();
        let jour = |n: i64| Some(chrono::Local::now().date_naive() + chrono::Duration::days(n));
        let ajouter = |t: &str, j| {
            let id = m.add_memory(MemoryKind::Fait, t, 3, None, None).unwrap();
            m.valable_jusqua(id, j).unwrap();
            id
        };
        let ancien = ajouter("Le plombier passe lundi.", jour(-1));
        let demain = ajouter("Le plombier passe vendredi.", jour(1));
        let v = m
            .rappeler("Quand passe le plombier ?", None, 5, 0.6)
            .unwrap();
        assert_eq!(v.iter().map(|m| m.id).collect::<Vec<_>>(), [demain, ancien]);
        assert!(v[1].passe() && !v[0].passe());
        // Le jour même, il compte encore.
        m.valable_jusqua(ancien, jour(0)).unwrap();
        assert!(!m.souvenir(ancien).unwrap().unwrap().passe());
    }

    #[test]
    fn un_mot_de_la_meme_famille_suffit() {
        let (_d, m) = memoire();
        for t in [
            "L'utilisateur a une allergie aux noix de cajou.",
            "Son vélo est de la marque Tamarin.",
            "Le plombier passe jeudi.",
        ] {
            m.add_memory(MemoryKind::Fait, t, 3, None, None).unwrap();
        }
        let v = m
            .rappeler("À quoi suis-je allergique ?", None, 8, 0.6)
            .unwrap();
        assert_eq!(v.len(), 1);
        assert!(v[0].content.contains("cajou"));
    }

    #[test]
    fn les_mots_courants_ne_rappellent_rien() {
        let (_d, m) = memoire();
        for t in [
            "L'utilisateur a un chat qui s'appelle Pixel.",
            "L'utilisateur préfère le thé au café.",
            "L'utilisateur habite à Lyon et travaille dans le bois.",
        ] {
            m.add_memory(MemoryKind::Fait, t, 3, None, None).unwrap();
        }
        let r = |q: &str| textes(m.rappeler(q, None, 6, 0.6).unwrap());
        assert!(r("Peux-tu faire quelque chose pour moi dans la journée ?").is_empty());
        assert_eq!(r("Comment va mon chat ?").len(), 1);
        // Terminaisons et accents différents.
        assert!(r("Quelle est ma boisson préférée, thé ou café ?")[0].contains("thé"));
        assert!(r("Bonjour !").is_empty());
    }

    #[test]
    fn sens_et_mots_se_renforcent() {
        assert_eq!(fusionner(&[1, 2, 3], &[3, 9])[0].0, 3);
        let (_d, mut m) = memoire();
        m.set_embedding_dim(2, "essai").unwrap();
        m.add_memory(
            MemoryKind::Fait,
            "Le vélo est bleu",
            3,
            None,
            Some(&[1.0, 0.0]),
        )
        .unwrap();
        m.add_memory(
            MemoryKind::Fait,
            "La voiture est verte",
            3,
            None,
            Some(&[0.0, 1.0]),
        )
        .unwrap();
        // Trop loin par le sens, absent par les mots : pas rappelé.
        let v = m
            .rappeler("ma bicyclette", Some(&[1.0, 0.05]), 6, 0.6)
            .unwrap();
        assert_eq!(textes(v), ["Le vélo est bleu"]);
    }

    #[test]
    fn archives_et_reecriture() {
        let (_d, m) = memoire();
        let a = m
            .add_memory(MemoryKind::Fait, "Il habite à Lyon", 3, None, None)
            .unwrap();
        let b = m
            .add_memory(MemoryKind::Fait, "Il a déménagé à Nantes", 3, None, None)
            .unwrap();
        assert_eq!(m.a_consolider(10).unwrap().len(), 2);
        m.archiver(a, "remplacé").unwrap();
        m.reecrire(b, "Il habite à Nantes (avant : Lyon)", None)
            .unwrap();
        m.consolide(b).unwrap();
        assert!(m.a_consolider(10).unwrap().is_empty());
        assert_eq!(m.count_memories().unwrap(), 1);
        assert_eq!(m.archives(5).unwrap()[0].0, "Il habite à Lyon");
        assert_eq!(m.search_text("Nantes", 5).unwrap().len(), 1);
    }
}
