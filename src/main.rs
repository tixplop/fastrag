use fastrag::config::{Config, Options};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "Usage : fastrag [--config <fichier>] [--dossier <chemin>]... [--port <n>] [--donnees <chemin>] | fastrag update | fastrag --version";

/// Lit les options (REQ-025). Erreur : message facultatif à afficher avant l'usage.
fn lire_options(args: &[String]) -> Result<(Option<PathBuf>, Options), Option<String>> {
    let mut chemin = None;
    let mut options = Options::default();
    let mut it = args.iter();
    while let Some(opt) = it.next() {
        if !matches!(
            opt.as_str(),
            "--config" | "--dossier" | "--port" | "--donnees"
        ) {
            return Err(None);
        }
        let valeur = it.next().ok_or(None)?;
        match opt.as_str() {
            "--config" => chemin = Some(PathBuf::from(valeur)),
            "--dossier" => options.dossiers.push(PathBuf::from(valeur)),
            "--donnees" => options.donnees = Some(PathBuf::from(valeur)),
            _ => {
                let port = valeur
                    .parse()
                    .map_err(|_| Some(format!("Valeur invalide pour --port : {valeur}")))?;
                options.port = Some(port);
            }
        }
    }
    Ok((chemin, options))
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [a] if a == "--version" => {
            println!("fastrag {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        [a] if a == "update" => return ExitCode::from(fastrag::update::lancer().await),
        _ => {}
    }
    let (chemin, options) = match lire_options(&args) {
        Ok(r) => r,
        Err(message) => {
            if let Some(m) = message {
                eprintln!("{m}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let depart = std::env::current_dir().unwrap_or_default();
    let config = match Config::assembler(chemin.as_deref(), &depart, options) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();
    match fastrag::service::demarrer(&config).await {
        Ok(mut service) => {
            println!("Service prêt sur http://{}", service.adresse);
            service.attendre().await;
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("Démarrage impossible : {e}");
            ExitCode::FAILURE
        }
    }
}
