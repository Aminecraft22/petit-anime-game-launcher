//! Traduzioni dell'interfaccia. Le chiavi sono il testo italiano; per
//! l'inglese c'è una tabella. La lingua si sceglie all'avvio.

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set_language(lang: &str) {
    ENGLISH.store(lang != "it", Ordering::Relaxed);
}

pub fn is_english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// Lingue selezionabili: (codice, nome mostrato).
pub const LANGUAGES: &[(&str, &str)] = &[("it", "Italiano"), ("en", "English")];

/// Novità della versione, in markup di AdwAboutDialog (<p>, <ul>, <li>).
pub const RELEASE_NOTES: &str = "<p>Prima versione del launcher.</p><ul><li>Installazione, aggiornamento e verifica del gioco dai server ufficiali.</li><li>Procedura guidata del primo avvio: umu-run, Proton e driver Intel scaricati in automatico.</li><li>Fix OLD Intel Integrated Graphics per le GPU Intel Gen9.</li><li>Gestione di Proton e del prefisso Wine, più account, FSR, Gamescope, GameMode, MangoHud.</li><li>Sfondo animato e notizie ufficiali, in italiano e in inglese.</li></ul>";

const EN: &[(&str, &str)] = &[
    // Finestra principale
    ("Gioca", "Play"),
    ("In gioco", "Playing"),
    ("Attendi…", "Please wait…"),
    ("Installa", "Install"),
    ("Aggiorna", "Update"),
    ("Non installato", "Not installed"),
    ("Non installato · disponibile {}", "Not installed · {} available"),
    ("Versione {} · aggiornamento {} disponibile", "Version {} · update {} available"),
    ("Versione {}", "Version {}"),
    ("Mai giocato con questo launcher", "Not played with this launcher yet"),
    ("Tempo di gioco: {}", "Playtime: {}"),
    ("In gioco da {}", "Playing for {}"),
    ("In gioco da meno di un minuto", "Playing for less than a minute"),
    ("Notizie", "News"),
    ("Annuncio", "Notice"),
    ("Evento", "Event"),
    ("Info", "Info"),
    ("Notizia", "News"),
    ("Menu", "Menu"),
    ("Impostazioni", "Settings"),
    ("Verifica e ripara i file", "Verify and repair files"),
    ("Apri cartella del gioco", "Open game folder"),
    ("Apri dati di gioco", "Open game data"),
    ("Apri cartella dei log", "Open logs folder"),
    ("Informazioni", "About"),
    ("Contatto i server…", "Contacting servers…"),
    ("Verifica dei file {} / {}", "Verifying files {} / {}"),
    ("Download {} / {} GB", "Downloading {} / {} GB"),
    ("{} rimanenti", "{} left"),
    ("Petit Planet {} pronto", "Petit Planet {} ready"),
    ("Avvio di Petit Planet…", "Starting Petit Planet…"),
    ("Petit Planet è già in esecuzione", "Petit Planet is already running"),
    ("In esecuzione con {}", "Running with {}"),
    ("Sessione di {} terminata", "Session of {} ended"),
    ("Server di HoYoverse non raggiungibili", "HoYoverse servers unreachable"),
    ("Attendi la fine dell'operazione in corso", "Wait for the current operation to finish"),
    ("Il gioco non è ancora installato", "The game is not installed yet"),
    ("Impossibile avviare il gioco", "Unable to start the game"),
    ("Operazione non riuscita", "Operation failed"),
    ("Errore di avvio", "Launch error"),
    ("GPU hang rilevato", "GPU hang detected"),
    (
        "Il kernel ha resettato la GPU durante la partita:\n\n{}\n\nSe hai una GPU Intel integrata vecchia, attiva \"Fix OLD Intel Integrated Graphics\" in Impostazioni → Compatibilità.\n\nLog: {}",
        "The kernel reset the GPU during the session:\n\n{}\n\nIf you have an old Intel integrated GPU, enable \"Fix OLD Intel Integrated Graphics\" in Settings → Compatibility.\n\nLog: {}",
    ),
    ("GPU Intel Gen9: per giocare serve il driver patchato (Fix OLD Intel Integrated Graphics)", "Intel Gen9 GPU: the patched driver is required to play (Fix OLD Intel Integrated Graphics)"),
    ("Installa driver", "Install driver"),
    ("Driver patchato installato", "Patched driver installed"),
    ("Driver non installato", "Driver not installed"),
    ("Compila prima il driver con driver/build-driver.sh (vedi README).", "Build the driver first with driver/build-driver.sh (see README)."),
    ("meno di un minuto", "less than a minute"),
    // Informazioni
    ("Basato su", "Built with"),
    (
        "Launcher non ufficiale per giocare a Petit Planet su Linux.",
        "Unofficial launcher to play Petit Planet on Linux.",
    ),
    (
        "Petit Planet è un marchio di HoYoverse. Questo launcher non è affiliato a HoYoverse. La grafica del gioco viene scaricata dalle API ufficiali di HoYoPlay e non è distribuita con il launcher.",
        "Petit Planet is a trademark of HoYoverse. This launcher is not affiliated with HoYoverse. Game artwork is downloaded from the official HoYoPlay API and is not distributed with the launcher.",
    ),
    // Impostazioni
    ("Generale", "General"),
    ("Componenti", "Components"),
    ("Compatibilità", "Compatibility"),
    ("Avvio", "Launch"),
    ("Aspetto", "Appearance"),
    ("Lingua del launcher", "Launcher language"),
    ("Si applica dopo il riavvio del launcher", "Applies after restarting the launcher"),
    ("Riavvia il launcher per cambiare lingua", "Restart the launcher to change language"),
    ("Sfondo", "Background"),
    ("Animato", "Animated"),
    ("Statico", "Static"),
    ("Personalizzato", "Custom"),
    ("Immagine personalizzata", "Custom image"),
    ("Nessuna immagine scelta", "No image selected"),
    ("Scegli…", "Choose…"),
    ("Scegli uno sfondo", "Choose a background"),
    ("Immagini", "Images"),
    ("Gioco", "Game"),
    ("Cartella del gioco", "Game folder"),
    ("Apri", "Open"),
    ("Dati di gioco", "Game data"),
    ("Log e dati locali del gioco nel prefisso", "Game logs and local data inside the prefix"),
    ("Lingue delle voci", "Voice languages"),
    ("Inglese", "English"),
    ("Giapponese", "Japanese"),
    ("Cinese", "Chinese"),
    ("Coreano", "Korean"),
    ("GameMode", "GameMode"),
    ("Avvia con gamemoderun", "Launch with gamemoderun"),
    ("MangoHud", "MangoHud"),
    ("Mostra FPS e statistiche", "Show FPS and statistics"),
    ("Grafica", "Graphics"),
    ("Rilevata {}: GPU Intel Gen9.", "Detected {}: Intel Gen9 GPU."),
    ("Nessuna GPU Intel Gen9 rilevata: la correzione non serve.", "No Intel Gen9 GPU detected: the fix is not needed."),
    ("Fix OLD Intel Integrated Graphics", "Fix OLD Intel Integrated Graphics"),
    ("Driver Vulkan patchato contro i GPU hang delle GPU Intel Gen9 (HD/UHD 5xx-6xx)", "Patched Vulkan driver against GPU hangs on Intel Gen9 GPUs (HD/UHD 5xx-6xx)"),
    ("Automatico", "Automatic"),
    ("Attivo", "On"),
    ("Disattivato", "Off"),
    ("Driver patchato", "Patched driver"),
    ("Installato in {}", "Installed in {}"),
    ("Reinstalla", "Reinstall"),
    ("Disattiva ottimizzazione PMA dello stencil", "Disable stencil PMA optimization"),
    ("PP_NO_STENCIL_PMA — la correzione vera, lasciala attiva", "PP_NO_STENCIL_PMA — the actual fix, keep it on"),
    ("Stall prima dei disegni con stencil", "Stall before stencil draws"),
    ("PP_STENCIL_STALL — non necessario, solo per diagnosi (più lento)", "PP_STENCIL_STALL — not needed, diagnostics only (slower)"),
    ("DXVK senza graphics pipeline library", "DXVK without graphics pipeline library"),
    ("dxvk.enableGraphicsPipelineLibrary = False — non necessario", "dxvk.enableGraphicsPipelineLibrary = False — not needed"),
    // Componenti e avvio
    ("Rimuovi", "Remove"),
    ("Rimosso", "Removed"),
    ("{} rimosso", "{} removed"),
    ("Installato (esterno)", "Installed (external)"),
    ("Scarica", "Download"),
    ("Download {}%", "Downloading {}%"),
    ("Installato", "Installed"),
    ("{} installato", "{} installed"),
    ("Download non riuscito", "Download failed"),
    ("Versione di Proton usata per avviare il gioco. Consigliato: dwproton.", "Proton version used to launch the game. Recommended: dwproton."),
    ("Automatico (dwproton più recente)", "Automatic (latest dwproton)"),
    ("Versione in uso", "Version in use"),
    ("Consigliato", "Recommended"),
    ("Alternativo", "Alternative"),
    ("Caricamento delle versioni…", "Loading versions…"),
    ("Elenco non disponibile", "List unavailable"),
    ("Prefisso Wine", "Wine prefix"),
    ("Contiene il login e i dati locali del gioco.", "Holds the game login and local data."),
    ("Cartella del prefisso", "Prefix folder"),
    ("Strumenti di Wine", "Wine tools"),
    ("Configurazione", "Configuration"),
    ("Editor del registro", "Registry editor"),
    ("Esplora file", "File explorer"),
    ("Ricrea prefisso", "Recreate prefix"),
    ("Il prefisso attuale viene rinominato come backup. Dovrai rifare il login nel gioco.", "The current prefix is renamed as a backup. You will need to log in again in the game."),
    ("Ricrea", "Recreate"),
    ("Ricreare il prefisso?", "Recreate the prefix?"),
    ("Il prefisso attuale verrà rinominato come backup e al prossimo avvio ne verrà creato uno nuovo. Dovrai rifare il login nel gioco.", "The current prefix will be renamed as a backup and a new one will be created on next launch. You will need to log in again in the game."),
    ("Annulla", "Cancel"),
    ("Backup del prefisso: {}", "Prefix backup: {}"),
    ("Nascondi (riappare alla chiusura del gioco)", "Hide (reappears when the game closes)"),
    ("Resta aperto", "Stay open"),
    ("Chiudi", "Close"),
    ("Dopo l'avvio del gioco", "After launching the game"),
    ("Cosa fa il launcher quando parte il gioco", "What the launcher does when the game starts"),
    ("Avanzate", "Advanced"),
    ("%command% viene sostituito dal comando del gioco, per esempio: gamescope -f -- %command%", "%command% is replaced with the game command, for example: gamescope -f -- %command%"),
    ("Comando di avvio", "Launch command"),
    ("Comando di avvio salvato", "Launch command saved"),
    ("Variabili d'ambiente (NOME=valore, separate da spazi)", "Environment variables (NAME=value, space separated)"),
    ("Variabili d'ambiente salvate", "Environment variables saved"),
    ("Gestore attività", "Task manager"),
    ("Riga di comando", "Command prompt"),
    ("Gamescope", "Gamescope"),
    ("Avvia il gioco dentro gamescope a schermo intero", "Run the game inside gamescope in fullscreen"),
    ("Wayland nativo", "Native Wayland"),
    ("PROTON_ENABLE_WAYLAND=1 — sperimentale, evita XWayland", "PROTON_ENABLE_WAYLAND=1 — experimental, avoids XWayland"),
    // Procedura guidata, componenti, account, schermo
    ("0 — più nitido", "0 — sharpest"),
    ("5 — più morbido", "5 — softest"),
    ("Account", "Accounts"),
    ("Account {} attivo", "Account {} active"),
    ("Account {} creato: fai il login al prossimo avvio", "Account {} created: log in on next launch"),
    ("Account {} salvato", "Account {} saved"),
    ("Avanti", "Next"),
    ("Avvia subito il download del gioco", "Start downloading the game right away"),
    ("Benvenuto", "Welcome"),
    ("Benvenuto!", "Welcome!"),
    ("Cerco la versione consigliata di Proton…", "Looking for the recommended Proton version…"),
    ("Chiudi il gioco prima di cambiare account", "Close the game before switching account"),
    ("Componenti non pronti", "Components not ready"),
    ("Continua comunque", "Continue anyway"),
    ("Da scaricare", "To download"),
    ("Download del driver patchato…", "Downloading the patched driver…"),
    ("Download di {}…", "Downloading {}…"),
    ("Download…", "Downloading…"),
    ("Driver Intel patchato", "Patched Intel driver"),
    ("Driver Intel patchato non installato", "Patched Intel driver not installed"),
    ("Driver non installato: viene scaricato già compilato", "Driver not installed: it is downloaded prebuilt"),
    ("Fine", "Done"),
    ("Già presente", "Already present"),
    ("Il kernel ha resettato la GPU durante la partita:\n\n{}\n\nSe hai una GPU Intel integrata vecchia, attiva \"Fix OLD Intel Integrated Graphics\" in Impostazioni → Compatibilità.\n\nLog: {}", "The kernel reset the GPU during the session:\n\n{}\n\nIf you have an old Intel integrated GPU, enable \"Fix OLD Intel Integrated Graphics\" in Settings → Compatibility.\n\nLog: {}"),
    ("Il launcher dimentica il login salvato. L'account HoYoverse non viene toccato.", "The launcher forgets the saved login. Your HoYoverse account is not affected."),
    ("In uso", "In use"),
    ("Ingrandisce il gioco alla risoluzione dello schermo con AMD FSR 1. Scegli nel gioco una risoluzione più bassa, a schermo intero senza bordi. Ogni volta che accendi o spegni FSR il gioco può cambiare risoluzione da solo: se compaiono bande nere, reimpostala nel gioco (es. 1280×720). Serve dwproton o GE-Proton.", "Upscales the game to your screen resolution with AMD FSR 1. Pick a lower resolution in game, in borderless fullscreen. Each time you turn FSR on or off the game may switch resolution by itself: if black bars appear, set it again in game (e.g. 1280×720). Needs dwproton or GE-Proton."),
    ("Inizia", "Get started"),
    ("Installato: {}", "Installed: {}"),
    ("Installazione del gioco", "Game installation"),
    ("Launcher non ufficiale per giocare a Petit Planet su Linux.", "Unofficial launcher to play Petit Planet on Linux."),
    ("Nasconde le versioni vecchie o non provate", "Hides old or untested versions"),
    ("Nessun account salvato", "No saved accounts"),
    ("Nitidezza", "Sharpness"),
    ("Non disponibile ora: potrai installarlo da Impostazioni → Compatibilità.\n{}", "Not available right now: you can install it later from Settings → Compatibility.\n{}"),
    ("Non riuscito: {}", "Failed: {}"),
    ("Nuovo account (il gioco chiederà il login)…", "New account (the game will ask you to log in)…"),
    ("Ogni lingua occupa qualche GB. Si possono cambiare dopo nelle impostazioni.", "Each language takes a few GB. You can change them later in settings."),
    ("Per giocare con più account HoYoverse: il launcher conserva il login di ciascuno e lo ripristina. Cambia account solo a gioco chiuso.", "To play with several HoYoverse accounts: the launcher keeps each login and restores it. Switch accounts only while the game is closed."),
    ("Petit Anime Game Launcher installa, aggiorna e avvia Petit Planet su Linux con Proton. In due passi scegliamo dove installare il gioco e scarichiamo quello che serve.", "Petit Anime Game Launcher installs, updates and runs Petit Planet on Linux with Proton. In two steps we pick where to install the game and download what is needed."),
    ("Petit Planet è un marchio di HoYoverse. Questo launcher non è affiliato a HoYoverse. La grafica del gioco viene scaricata dalle API ufficiali di HoYoPlay e non è distribuita con il launcher.", "Petit Planet is a trademark of HoYoverse. This launcher is not affiliated with HoYoverse. Game artwork is downloaded from the official HoYoPlay APIs and is not distributed with the launcher."),
    ("Preparo i componenti…", "Preparing components…"),
    ("Rilevata {}: il launcher scaricherà anche il driver patchato che evita il blocco del gioco sulle GPU Intel Gen9.", "Detected {}: the launcher will also download the patched driver that stops the game from freezing on Intel Gen9 GPUs."),
    ("Rimuovere l'account {}?", "Remove account {}?"),
    ("Salva l'account attuale con il nome…", "Save the current account as…"),
    ("Salva quello con cui hai fatto il login per poterci tornare dopo.", "Save the one you are logged in with to come back to it later."),
    ("Scarica e termina", "Download and finish"),
    ("Schermo", "Display"),
    ("Se il gioco è già installato, scegli la sua cartella: verranno scaricati solo i file mancanti.", "If the game is already installed, pick its folder: only missing files will be downloaded."),
    ("Servono {} (download {}) · liberi {}", "Needs {} (download {}) · {} free"),
    ("Solo versioni consigliate", "Recommended versions only"),
    ("Spazio libero: {}", "Free space: {}"),
    ("Strumenti che servono per far girare il gioco su Linux. Vengono scaricati nella cartella del launcher, senza toccare il sistema.", "Tools needed to run the game on Linux. They are downloaded into the launcher folder, without touching your system."),
    ("Usa", "Use"),
    ("spazio insufficiente", "not enough space"),
    (RELEASE_NOTES, "<p>First release of the launcher.</p><ul><li>Install, update and verify the game from the official servers.</li><li>First-run setup: umu-run, Proton and the Intel driver are downloaded automatically.</li><li>Fix OLD Intel Integrated Graphics for Intel Gen9 GPUs.</li><li>Proton and Wine prefix management, multiple accounts, FSR, Gamescope, GameMode, MangoHud.</li><li>Animated background and official news, in Italian and English.</li></ul>"),
];

/// Traduce un testo italiano nella lingua scelta.
pub fn tr(it: &'static str) -> &'static str {
    if !is_english() {
        return it;
    }
    EN.iter().find(|(k, _)| *k == it).map(|(_, v)| *v).unwrap_or(it)
}

/// Come `tr`, sostituendo i `{}` in ordine con gli argomenti.
pub fn trf(it: &'static str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = tr(it);
    for a in args {
        match rest.split_once("{}") {
            Some((before, after)) => {
                out.push_str(before);
                out.push_str(a);
                rest = after;
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_translates() {
        set_language("it");
        assert_eq!(trf("Versione {}", &["1.0.0"]), "Versione 1.0.0");
        set_language("en");
        assert_eq!(tr("Gioca"), "Play");
        assert_eq!(trf("Versione {} · aggiornamento {} disponibile", &["1.0", "1.1"]), "Version 1.0 · update 1.1 available");
        assert_eq!(tr("testo senza traduzione"), "testo senza traduzione");
        set_language("it");
    }
}
