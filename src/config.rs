//! Lecture de la configuration TOML (REQ-001).

use serde::Deserialize;
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Embedding {
    pub url: String,
    pub cle_env: String,
    pub modele: String,
}

impl Default for Embedding {
    fn default() -> Self {
        Self {
            url: "https://api.openai.com/v1".into(),
            cle_env: "FASTRAG_CLE_EMBEDDING".into(),
            modele: "bge-m3".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Reranker {
    pub actif: bool,
    pub url: String,
    pub cle_env: String,
    pub modele: String,
}

impl Default for Reranker {
    fn default() -> Self {
        Self {
            actif: false,
            url: "https://api.openai.com/v1".into(),
            cle_env: "FASTRAG_CLE_RERANKER".into(),
            modele: "bge-reranker-v2-m3".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub dossiers: Vec<PathBuf>,
    pub embedding: Embedding,
    pub reranker: Reranker,
    pub port: u16,
    pub dossier_donnees: PathBuf,
    /// Délai avant un nouvel essai quand le provider d'embedding échoue.
    pub reessai_secondes: u64,
    /// Période de la relecture des dossiers sous `/mnt/` (REQ-008).
    pub releve_secondes: u64,
    /// Délai de regroupement des événements de surveillance, en millisecondes (REQ-008).
    pub regroupement_ms: u64,
    /// Relire tous les dossiers périodiquement au lieu d'utiliser inotify (REQ-008).
    pub forcer_releve: bool,
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            dossiers: Vec::new(),
            embedding: Embedding::default(),
            reranker: Reranker::default(),
            port: 7878,
            dossier_donnees: home().join(".local/share/fastrag"),
            reessai_secondes: 30,
            releve_secondes: 5,
            regroupement_ms: 300,
            forcer_releve: false,
        }
    }
}

/// Options de la ligne de commande (REQ-025) ; elles l'emportent sur les fichiers.
#[derive(Debug, Default, Clone)]
pub struct Options {
    pub dossiers: Vec<PathBuf>,
    pub port: Option<u16>,
    pub donnees: Option<PathBuf>,
}

/// Lit un fichier ; `None` si absent et non explicite.
fn lire(fichier: &Path, explicite: bool) -> Result<Option<String>, ErreurConfig> {
    match std::fs::read_to_string(fichier) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !explicite => Ok(None),
        Err(e) => Err(ErreurConfig {
            fichier: fichier.to_path_buf(),
            detail: format!("fichier illisible ({e})"),
        }),
    }
}

/// Lit un fichier seul en `Config` (pour que l'erreur nomme ce fichier), puis rend sa table.
fn table_validee(texte: &str, fichier: &Path) -> Result<toml::Table, ErreurConfig> {
    Config::depuis_texte(texte, fichier)?;
    toml::from_str(texte).map_err(|e| ErreurConfig {
        fichier: fichier.to_path_buf(),
        detail: e.to_string(),
    })
}

/// Joint au dossier `racine` les chemins relatifs `dossiers` et `dossier_donnees`.
fn absolutiser(table: &mut toml::Table, racine: &Path) {
    let joindre = |v: &mut toml::Value| {
        if let toml::Value::String(s) = v {
            *s = racine.join(&*s).display().to_string();
        }
    };
    if let Some(toml::Value::Array(liste)) = table.get_mut("dossiers") {
        liste.iter_mut().for_each(joindre);
    }
    if let Some(v) = table.get_mut("dossier_donnees") {
        joindre(v);
    }
}

/// Fusion champ par champ ; les tables sont fusionnées, les autres valeurs remplacées.
fn fusionner(base: &mut toml::Table, par_dessus: toml::Table) {
    for (cle, valeur) in par_dessus {
        match (base.get_mut(&cle), valeur) {
            (Some(toml::Value::Table(b)), toml::Value::Table(v)) => fusionner(b, v),
            (_, v) => {
                base.insert(cle, v);
            }
        }
    }
}

/// Erreur de configuration : nomme toujours le fichier, et le champ quand il est connu.
#[derive(Debug)]
pub struct ErreurConfig {
    pub fichier: PathBuf,
    pub detail: String,
}

impl fmt::Display for ErreurConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Configuration invalide ({}) : {}",
            self.fichier.display(),
            self.detail
        )
    }
}

impl std::error::Error for ErreurConfig {}

impl Config {
    /// Chemin par défaut : `~/.config/fastrag/config.toml`.
    pub fn chemin_par_defaut() -> PathBuf {
        home().join(".config/fastrag/config.toml")
    }

    /// Charge le fichier donné, ou celui par défaut. Le fichier par défaut peut être absent
    /// (valeurs par défaut) ; un fichier donné explicitement doit exister.
    pub fn charger(chemin: Option<&Path>) -> Result<Config, ErreurConfig> {
        let (fichier, explicite) = match chemin {
            Some(p) => (p.to_path_buf(), true),
            None => (Self::chemin_par_defaut(), false),
        };
        let Some(texte) = lire(&fichier, explicite)? else {
            return Ok(Config::default());
        };
        Self::depuis_texte(&texte, &fichier)
    }

    /// Assemble la configuration : valeurs par défaut, fichier global (ou `--config`), fichier
    /// local `.fastrag/config.toml` (cherché depuis `depart` puis ses parents), options (REQ-025).
    pub fn assembler(
        global: Option<&Path>,
        depart: &Path,
        options: Options,
    ) -> Result<Config, ErreurConfig> {
        let (fichier, explicite) = match global {
            Some(p) => (p.to_path_buf(), true),
            None => (Self::chemin_par_defaut(), false),
        };
        let mut table = match lire(&fichier, explicite)? {
            Some(t) => table_validee(&t, &fichier)?,
            None => toml::Table::new(),
        };
        if let Some(local) = depart
            .ancestors()
            .map(|d| d.join(".fastrag/config.toml"))
            .find(|f| f.is_file())
        {
            let texte = lire(&local, true)?.unwrap_or_default();
            let mut locale = table_validee(&texte, &local)?;
            let racine = local.parent().and_then(Path::parent).unwrap_or(depart);
            absolutiser(&mut locale, racine);
            fusionner(&mut table, locale);
        }
        let mut config: Config = table
            .try_into()
            .map_err(|e: toml::de::Error| ErreurConfig {
                fichier,
                detail: e.to_string(),
            })?;
        if !options.dossiers.is_empty() {
            config.dossiers = options.dossiers;
        }
        if let Some(p) = options.port {
            config.port = p;
        }
        if let Some(d) = options.donnees {
            config.dossier_donnees = d;
        }
        Ok(config)
    }

    pub fn depuis_texte(texte: &str, fichier: &Path) -> Result<Config, ErreurConfig> {
        let config: Config = toml::from_str(texte).map_err(|e| ErreurConfig {
            fichier: fichier.to_path_buf(),
            detail: e.to_string(),
        })?;
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(nom: &str) -> PathBuf {
        let d = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let d = d.join(format!("config_{nom}_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn req001_ac1_champs_lus() {
        let d = tmp("champs");
        let f = d.join("c.toml");
        std::fs::write(
            &f,
            r#"
dossiers = ["/a", "/b"]
port = 9000
dossier_donnees = "/donnees"
[embedding]
url = "http://x/v1"
cle_env = "MA_CLE"
modele = "m1"
[reranker]
actif = true
url = "http://r/v1"
cle_env = "CLE_R"
modele = "m2"
"#,
        )
        .unwrap();
        let c = Config::charger(Some(&f)).unwrap();
        assert_eq!(c.dossiers, vec![PathBuf::from("/a"), PathBuf::from("/b")]);
        assert_eq!(c.port, 9000);
        assert_eq!(c.dossier_donnees, PathBuf::from("/donnees"));
        assert_eq!(c.embedding.url, "http://x/v1");
        assert_eq!(c.embedding.cle_env, "MA_CLE");
        assert_eq!(c.embedding.modele, "m1");
        assert!(c.reranker.actif);
        assert_eq!(c.reranker.url, "http://r/v1");
        assert_eq!(c.reranker.cle_env, "CLE_R");
        assert_eq!(c.reranker.modele, "m2");
    }

    #[test]
    fn req001_ac1_champs_absents_valeurs_par_defaut() {
        let c = Config::depuis_texte("port = 8000\n", Path::new("c.toml")).unwrap();
        assert_eq!(c.port, 8000);
        assert!(c.dossiers.is_empty());
        assert_eq!(c.embedding.modele, "bge-m3");
        assert_eq!(c.reranker.modele, "bge-reranker-v2-m3");
        assert!(!c.reranker.actif);
        assert!(c.dossier_donnees.ends_with(".local/share/fastrag"));
        let vide = Config::depuis_texte("", Path::new("c.toml")).unwrap();
        assert_eq!(vide.port, 7878);
        assert_eq!(vide, Config::default());
    }

    #[test]
    fn req001_ac2_valeur_invalide_nomme_fichier_et_champ() {
        let d = tmp("invalide");
        let f = d.join("mauvais.toml");
        std::fs::write(&f, "[embedding]\nmodele = 12\n").unwrap();
        let msg = Config::charger(Some(&f)).unwrap_err().to_string();
        assert!(msg.contains("mauvais.toml"), "{msg}");
        assert!(msg.contains("modele"), "{msg}");
    }

    #[test]
    fn req001_ac2_champ_inconnu_et_toml_casse() {
        let d = tmp("inconnu");
        let f = d.join("c.toml");
        std::fs::write(&f, "portt = 1\n").unwrap();
        let msg = Config::charger(Some(&f)).unwrap_err().to_string();
        assert!(msg.contains("c.toml") && msg.contains("portt"), "{msg}");
        std::fs::write(&f, "port = = 1\n").unwrap();
        let msg = Config::charger(Some(&f)).unwrap_err().to_string();
        assert!(msg.contains("c.toml") && msg.contains("port"), "{msg}");
    }

    #[test]
    fn req001_ac2_fichier_illisible() {
        let d = tmp("absent");
        let f = d.join("absent.toml");
        let msg = Config::charger(Some(&f)).unwrap_err().to_string();
        assert!(msg.contains("absent.toml"), "{msg}");
    }

    #[test]
    fn exemple_documente_est_valide() {
        let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("config.example.toml");
        let c = Config::charger(Some(&f)).unwrap();
        assert_eq!(c.port, 7878);
        assert_eq!(c.dossiers.len(), 2);
        assert_eq!(c.embedding.modele, "bge-m3");
    }

    fn ecrire(d: &Path, rel: &str, texte: &str) -> PathBuf {
        let f = d.join(rel);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, texte).unwrap();
        f
    }

    #[test]
    fn req025_ac1_options_remplacent_les_champs() {
        let d = tmp("opts");
        let g = ecrire(
            &d,
            "g.toml",
            "dossiers = [\"/g\"]\nport = 1\nreessai_secondes = 9\n",
        );
        let o = Options {
            dossiers: vec!["/x".into(), "/y".into()],
            port: Some(4242),
            donnees: Some("/donnees".into()),
        };
        let c = Config::assembler(Some(&g), &d, o).unwrap();
        assert_eq!(c.dossiers, vec![PathBuf::from("/x"), PathBuf::from("/y")]);
        assert_eq!(c.port, 4242);
        assert_eq!(c.dossier_donnees, PathBuf::from("/donnees"));
        assert_eq!(c.reessai_secondes, 9);
        let c = Config::assembler(Some(&g), &d, Options::default()).unwrap();
        assert_eq!(c.dossiers, vec![PathBuf::from("/g")]);
        assert_eq!(c.port, 1);
    }

    #[test]
    fn req025_ac2_local_remplace_champ_par_champ_dans_un_parent() {
        let d = tmp("local");
        let g = ecrire(
            &d,
            "g.toml",
            "dossiers = [\"/g\"]\nport = 1\n[embedding]\nurl = \"http://g\"\nmodele = \"mg\"\n",
        );
        ecrire(
            &d,
            "proj/.fastrag/config.toml",
            "[embedding]\nmodele = \"ml\"\n",
        );
        let sous = d.join("proj/a/b");
        std::fs::create_dir_all(&sous).unwrap();
        let c = Config::assembler(Some(&g), &sous, Options::default()).unwrap();
        assert_eq!(c.embedding.modele, "ml");
        assert_eq!(c.embedding.url, "http://g");
        assert_eq!(c.port, 1);
        assert_eq!(c.dossiers, vec![PathBuf::from("/g")]);
        ecrire(&d, "proj/.fastrag/config.toml", "dossiers = [\"/l\"]\n");
        let c = Config::assembler(Some(&g), &sous, Options::default()).unwrap();
        assert_eq!(c.dossiers, vec![PathBuf::from("/l")]);
        assert_eq!(c.embedding.modele, "mg");
    }

    #[test]
    fn req025_ac3_chemins_relatifs_du_local_partent_du_dossier_de_fastrag() {
        let d = tmp("relatif");
        let g = ecrire(&d, "g.toml", "");
        ecrire(
            &d,
            "proj/.fastrag/config.toml",
            "dossiers = [\".\", \"/abs\"]\ndossier_donnees = \".fastrag/index\"\n",
        );
        let sous = d.join("proj/sous");
        std::fs::create_dir_all(&sous).unwrap();
        let c = Config::assembler(Some(&g), &sous, Options::default()).unwrap();
        assert_eq!(c.dossiers, vec![d.join("proj/."), PathBuf::from("/abs")]);
        assert_eq!(c.dossier_donnees, d.join("proj/.fastrag/index"));
    }

    #[test]
    fn req025_ac4_priorite_options_local_global() {
        let d = tmp("priorite");
        let g = ecrire(&d, "g.toml", "port = 1\nreessai_secondes = 5\n");
        ecrire(&d, ".fastrag/config.toml", "port = 2\n");
        let c = Config::assembler(Some(&g), &d, Options::default()).unwrap();
        assert_eq!((c.port, c.reessai_secondes), (2, 5));
        let o = Options {
            port: Some(3),
            ..Options::default()
        };
        assert_eq!(Config::assembler(Some(&g), &d, o).unwrap().port, 3);
    }

    #[test]
    fn req025_ac5_local_invalide_nomme_fichier_et_champ() {
        let d = tmp("local_invalide");
        let g = ecrire(&d, "g.toml", "");
        for (texte, champ) in [
            ("port = \"x\"\n", "port"),
            ("portt = 1\n", "portt"),
            ("port = = 1\n", "port"),
        ] {
            let f = ecrire(&d, ".fastrag/config.toml", texte);
            let msg = Config::assembler(Some(&g), &d, Options::default())
                .unwrap_err()
                .to_string();
            assert!(msg.contains(&f.display().to_string()), "{msg}");
            assert!(msg.contains(champ), "{msg}");
        }
    }
}
