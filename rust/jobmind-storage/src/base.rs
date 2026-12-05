//! La base de Jobmind : `data\jobmind.db` dans le dossier de données donné par Mindset (SQLite rangé dans l'exe, avec
//! la recherche dans tout le texte des offres, FTS5).
//!
//! Les tables viennent des migrations numérotées ([`MIGRATIONS`]), chacune appliquée une seule fois, dans une
//! transaction (tout ou rien), et notée dans la table `migrations` (sa version, son nom, sa date) ; `PRAGMA
//! user_version` suit. Ouvrir une base déjà à jour ne change rien. Une base faite par une version plus récente de
//! Jobmind (une migration inconnue d'ici) n'est jamais touchée : [`ErreurBase::Future`].
//! Une base existante qui va être migrée est d'abord copiée dans `sauvegardesvant-mise-a-jour-vN.db`.
//!
//! Une migration publiée ne change plus jamais : un changement de tables est une nouvelle migration, à la suite.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};

use crate::moment::Moment;

/// Le dossier de la base, dans le dossier de données.
pub const DOSSIER: &str = "data";
/// Le fichier de la base.
pub const FICHIER: &str = "jobmind.db";

/// Une migration : sa version (1, 2, 3... sans trou), son nom (pour le journal) et son SQL.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: u32,
    pub nom: &'static str,
    pub sql: &'static str,
}

/// Toutes les migrations, dans l'ordre.
pub const MIGRATIONS: &[Migration] = &[
    Migration { version: 1, nom: "les tables du plan", sql: include_str!("migrations/0001_tables.sql") },
    Migration { version: 2, nom: "le suivi à la main", sql: include_str!("migrations/0002_suivi.sql") },
    Migration { version: 3, nom: "mon profil", sql: include_str!("migrations/0003_profil.sql") },
    Migration { version: 4, nom: "les offres", sql: include_str!("migrations/0004_offres.sql") },
    Migration { version: 5, nom: "les pages des sites", sql: include_str!("migrations/0005_pages.sql") },
    Migration { version: 6, nom: "la lecture et le tri", sql: include_str!("migrations/0006_lecture.sql") },
    Migration { version: 7, nom: "la boîte mail", sql: include_str!("migrations/0007_mails.sql") },
    Migration { version: 8, nom: "la candidature préparée", sql: include_str!("migrations/0008_preparations.sql") },
    Migration { version: 9, nom: "le style", sql: include_str!("migrations/0009_style.sql") },
    Migration { version: 10, nom: "l'envoi par mail", sql: include_str!("migrations/0010_envois.sql") },
    Migration { version: 11, nom: "l'envoi sur le site", sql: include_str!("migrations/0011_envois_site.sql") },
    Migration {
        version: 12,
        nom: "le tableau de bord et le rafraîchissement",
        sql: include_str!("migrations/0012_tableau.sql"),
    },
    Migration { version: 13, nom: "les offres retirées", sql: include_str!("migrations/0013_retirees.sql") },
    Migration { version: 14, nom: "le site de l'entreprise", sql: include_str!("migrations/0014_site_entreprise.sql") },
    Migration { version: 15, nom: "les offres analysées", sql: include_str!("migrations/0015_analyses.sql") },
    Migration { version: 16, nom: "les corrections du parcours", sql: include_str!("migrations/0016_parcours.sql") },
    Migration {
        version: 17,
        nom: "le ménage et la réponse de Claude gardée",
        sql: include_str!("migrations/0017_menage.sql"),
    },
];

/// La version de la base que cette version de Jobmind connaît (la dernière migration).
pub fn version_connue() -> u32 {
    MIGRATIONS.last().map_or(0, |m| m.version)
}

/// Pourquoi la base n'a pas pu être ouverte.
#[derive(Debug, thiserror::Error)]
pub enum ErreurBase {
    #[error("dossier de la base non créé ({0})")]
    Dossier(#[from] std::io::Error),
    #[error("SQLite : {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error(
        "base faite par une version plus récente de Jobmind (version {trouvee}, celle-ci connaît jusqu'à {connue})"
    )]
    Future { trouvee: u32, connue: u32 },
}

/// La base ouverte.
pub struct Base {
    connexion: Connection,
    chemin: Option<PathBuf>,
    /// La copie faite juste avant les migrations de cette ouverture : le nom du fichier, ou pourquoi elle n'a pas pu
    /// être faite (rien : aucune migration sur une base existante)
    copie_avant: Option<Result<String, String>>,
}

/// Le début du nom des copies faites juste avant une mise à jour de la base, dans le dossier des sauvegardes.
pub const PREFIXE_AVANT_MISE_A_JOUR: &str = "avant-mise-a-jour-v";
/// Les copies d'avant une mise à jour gardées (les plus récentes).
pub const AVANT_MISE_A_JOUR_GARDEES: usize = 2;

/// « avant-mise-a-jour-v16.db » : la version (rien si le nom n'est pas exactement de cette forme).
fn version_avant_mise_a_jour(nom: &str) -> Option<u32> {
    let v = nom.strip_prefix(PREFIXE_AVANT_MISE_A_JOUR)?.strip_suffix(".db")?;
    (!v.is_empty() && v.chars().all(|c| c.is_ascii_digit())).then(|| v.parse().ok()).flatten()
}

/// La table des migrations appliquées (hors migrations numérotées : elle doit exister avant elles).
const TABLE_MIGRATIONS: &str = "CREATE TABLE IF NOT EXISTS migrations (
    version      INTEGER PRIMARY KEY,
    nom          TEXT NOT NULL,
    appliquee_le TEXT NOT NULL
)";

impl Base {
    /// Le chemin de la base dans ce dossier de données (`<dossier>\data\jobmind.db`).
    pub fn chemin_dans(dossier_donnees: &Path) -> PathBuf {
        dossier_donnees.join(DOSSIER).join(FICHIER)
    }

    /// Ouvre la base de ce dossier de données (créée si elle n'existe pas, avec son dossier `data`), puis applique les
    /// migrations qui manquent. Rend aussi les versions appliquées à cette ouverture (aucune : la base était à jour).
    pub fn ouvrir(dossier_donnees: &Path, maintenant: Moment) -> Result<(Base, Vec<u32>), ErreurBase> {
        let chemin = Base::chemin_dans(dossier_donnees);
        if let Some(d) = chemin.parent() {
            std::fs::create_dir_all(d)?;
        }
        let connexion = Connection::open(&chemin)?;
        Base::preparer(connexion, Some(chemin), maintenant)
    }

    /// La base de ce dossier de données a été faite par une version plus récente de Jobmind (elle est seulement lue,
    /// jamais créée ni changée). Faux si elle n'existe pas ou ne se lit pas.
    pub fn plus_recente(dossier_donnees: &Path) -> bool {
        use rusqlite::OpenFlags;
        let chemin = Base::chemin_dans(dossier_donnees);
        if !chemin.is_file() {
            return false;
        }
        let Ok(c) = Connection::open_with_flags(&chemin, OpenFlags::SQLITE_OPEN_READ_ONLY) else { return false };
        c.query_row("SELECT COALESCE(MAX(version), 0) FROM migrations", [], |r| r.get::<_, u32>(0))
            .is_ok_and(|v| v > version_connue())
    }

    /// Une base en mémoire (les tests), migrée comme une vraie.
    pub fn en_memoire(maintenant: Moment) -> Result<(Base, Vec<u32>), ErreurBase> {
        Base::preparer(Connection::open_in_memory()?, None, maintenant)
    }

    fn preparer(
        connexion: Connection,
        chemin: Option<PathBuf>,
        maintenant: Moment,
    ) -> Result<(Base, Vec<u32>), ErreurBase> {
        // (les liens entre tables vérifiés ; une base prise par un autre instant attend un peu avant d'échouer)
        connexion.pragma_update(None, "foreign_keys", "ON")?;
        connexion.busy_timeout(std::time::Duration::from_secs(3))?;
        let mut base = Base { connexion, chemin, copie_avant: None };
        let appliquees = base.migrer(MIGRATIONS, maintenant)?;
        Ok((base, appliquees))
    }

    /// Applique les migrations qui manquent, dans l'ordre, chacune dans sa transaction.
    fn migrer(&mut self, migrations: &[Migration], maintenant: Moment) -> Result<Vec<u32>, ErreurBase> {
        self.connexion.execute_batch(TABLE_MIGRATIONS)?;
        let actuelle = self.version()?;
        let connue = migrations.last().map_or(0, |m| m.version);
        if actuelle > connue {
            return Err(ErreurBase::Future { trouvee: actuelle, connue });
        }
        // Une base existante qui va changer : une copie juste avant, pour revenir à l'état d'avant si une migration
        // transformait mal les données (une base neuve, en mémoire ou déjà à jour : rien à copier). Une copie
        // impossible est notée au journal, sans empêcher l'ouverture (chaque migration reste tout ou rien).
        if actuelle > 0
            && actuelle < connue
            && let Some(chemin) = self.chemin.clone()
        {
            self.copie_avant = Some(self.copier_avant_mise_a_jour(&chemin, actuelle));
        }
        let mut appliquees = Vec::new();
        for m in migrations.iter().filter(|m| m.version > actuelle) {
            let t = self.connexion.transaction()?;
            t.execute_batch(m.sql)?;
            t.execute(
                "INSERT INTO migrations (version, nom, appliquee_le) VALUES (?1, ?2, ?3)",
                params![m.version, m.nom, maintenant.iso()],
            )?;
            t.pragma_update(None, "user_version", m.version)?;
            t.commit()?;
            appliquees.push(m.version);
        }
        Ok(appliquees)
    }

    /// Copie cohérente de la base (`VACUUM INTO`, écrite à côté puis renommée) dans
    /// `<dossier de données>\sauvegardes\avant-mise-a-jour-vN.db` (N : la version trouvée) ; garde les
    /// [`AVANT_MISE_A_JOUR_GARDEES`] plus récentes (jamais un autre fichier). Rend le nom de la copie.
    fn copier_avant_mise_a_jour(&self, chemin: &Path, version: u32) -> Result<String, String> {
        let dossier_donnees = chemin.parent().and_then(Path::parent).ok_or("dossier de données introuvable")?;
        let dossier = dossier_donnees.join(crate::sauvegarde::DOSSIER);
        std::fs::create_dir_all(&dossier).map_err(|e| e.to_string())?;
        let nom = format!("{PREFIXE_AVANT_MISE_A_JOUR}{version}.db");
        let cible = dossier.join(&nom);
        let a_cote = dossier.join(format!("{nom}.{}", crate::sauvegarde::unique("ecriture")));
        let texte = a_cote.to_str().ok_or("chemin du dossier de données illisible")?;
        let fait = self
            .connexion
            .execute("VACUUM INTO ?1", [texte])
            .map_err(|e| e.to_string())
            .and_then(|_| std::fs::rename(&a_cote, &cible).map_err(|e| e.to_string()));
        if let Err(e) = fait {
            let _ = std::fs::remove_file(&a_cote);
            return Err(e);
        }
        let mut l: Vec<(u32, String)> = std::fs::read_dir(&dossier)
            .map(|e| {
                e.flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                    .filter_map(|e| e.file_name().to_str().map(str::to_string))
                    .filter_map(|n| version_avant_mise_a_jour(&n).map(|v| (v, n)))
                    .collect()
            })
            .unwrap_or_default();
        l.sort_by_key(|a| std::cmp::Reverse(a.0));
        for (_, vieux) in l.into_iter().skip(AVANT_MISE_A_JOUR_GARDEES) {
            let _ = std::fs::remove_file(dossier.join(vieux));
        }
        Ok(nom)
    }

    /// La version de la base : la dernière migration appliquée (0 : aucune).
    pub fn version(&self) -> Result<u32, ErreurBase> {
        Ok(self.connexion.query_row("SELECT COALESCE(MAX(version), 0) FROM migrations", [], |r| r.get(0))?)
    }

    /// Le fichier de la base (aucun pour une base en mémoire).
    pub fn chemin(&self) -> Option<&Path> {
        self.chemin.as_deref()
    }

    /// La connexion, pour les lectures et écritures des étapes suivantes.
    pub fn connexion(&self) -> &Connection {
        &self.connexion
    }

    /// Applique jusqu'à cette version seulement (les tests : une base de la version d'avant, puis migrée).
    #[doc(hidden)]
    pub fn en_memoire_jusqua(version: u32, maintenant: Moment) -> Result<Base, ErreurBase> {
        let connexion = Connection::open_in_memory()?;
        connexion.pragma_update(None, "foreign_keys", "ON")?;
        let mut base = Base { connexion, chemin: None, copie_avant: None };
        let jusqua: Vec<Migration> = MIGRATIONS.iter().filter(|m| m.version <= version).copied().collect();
        base.migrer(&jusqua, maintenant)?;
        Ok(base)
    }

    /// Applique les migrations qui manquent à une base déjà ouverte (les tests, après [`Base::en_memoire_jusqua`]).
    #[doc(hidden)]
    pub fn migrer_tout(&mut self, maintenant: Moment) -> Result<Vec<u32>, ErreurBase> {
        self.migrer(MIGRATIONS, maintenant)
    }

    /// Une ligne pour le journal : la base, sa version, et les migrations appliquées à l'ouverture.
    pub fn ligne_journal(&self, appliquees: &[u32]) -> String {
        let version = self.version().unwrap_or(0);
        if appliquees.is_empty() {
            format!("Base : {DOSSIER}\\{FICHIER} prête (version {version})")
        } else {
            let liste: Vec<String> = appliquees.iter().map(u32::to_string).collect();
            let (m, a) = if liste.len() > 1 { ("migrations", "appliquées") } else { ("migration", "appliquée") };
            let copie = match &self.copie_avant {
                None => String::new(),
                Some(Ok(nom)) => format!(", copie d'avant : sauvegardes\\{nom}"),
                Some(Err(e)) => format!(", copie d'avant pas faite : {e}"),
            };
            format!("Base : {DOSSIER}\\{FICHIER} prête (version {version}, {m} {} {a}{copie})", liste.join(", "))
        }
    }

    /// La copie faite juste avant les migrations de cette ouverture (rien : aucune migration sur une base existante).
    pub fn copie_avant_mise_a_jour(&self) -> Option<&Result<String, String>> {
        self.copie_avant.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les migrations sont numérotées 1, 2, 3... sans trou ni doublon.
    #[test]
    fn migrations_numerotees() {
        for (i, m) in MIGRATIONS.iter().enumerate() {
            assert_eq!(m.version as usize, i + 1, "{}", m.nom);
            assert!(!m.sql.trim().is_empty());
        }
        assert_eq!(version_connue(), MIGRATIONS.len() as u32);
    }
}
