use std::fs::DirBuilder;
use std::io::{BufRead, IsTerminal};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender, SyncSender};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tacita_cli::session::Session;
use tacita_core::address::RelayAddress;
use tacita_core::client::{Client, Event, Message};
use tacita_core::content::Content;
use tacita_core::delivery::EnvelopeId;
use tacita_core::device::Identity;
use tacita_core::invite::Invite;
use tacita_core::store::{Secret, Store};

/// How much of the history to show when reopening.
const HISTORY: u32 = 20;

/// Development client: one conversation, saved encrypted. Not audited.
#[derive(Parser)]
#[command(name = "tacita", version)]
struct Args {
    /// Folder for the database [default: ~/.local/share/tacita]. Each folder
    /// holds one conversation.
    #[arg(long, global = true)]
    data: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print an invite and wait for someone to join.
    Invite {
        /// The address that the relay prints when it starts.
        #[arg(long, value_parser = parse_relay)]
        relay: RelayAddress,
    },
    /// Join the conversation offered by an invite.
    Join {
        /// The same relay as the invite.
        #[arg(long, value_parser = parse_relay)]
        relay: RelayAddress,
        /// The invite. If missing, it is read from the first line of input.
        invite: Option<String>,
    },
    /// Continue the saved conversation.
    Open,
}

enum Input {
    Line(String),
    Closed,
    /// The receiving thread waits to know whether to confirm it.
    Envelope(EnvelopeId, Vec<u8>, SyncSender<bool>),
}

fn main() -> Result<()> {
    let args = Args::parse();
    let folder = match args.data {
        Some(folder) => folder,
        None => default_folder()?,
    };
    let mut session = match args.command {
        Command::Invite { relay } => Session::invite(open_client(&folder, true)?, &relay)?,
        Command::Join { relay, invite } => {
            let client = open_client(&folder, true)?;
            let invite = match invite {
                Some(invite) => invite,
                None => {
                    println!("Paste the invite:");
                    read_line()?
                }
            };
            let invite: Invite = invite.trim().parse().context("the invite is not valid")?;
            Session::join(client, &relay, &invite)?
        }
        Command::Open => Session::open(open_client(&folder, false)?)?,
    };

    if let Some(invite) = session.pending_invite()? {
        println!("Send this invite to one person. It works once:\n\n{invite}\n");
        println!("Waiting for them to join...");
    } else {
        announce(&mut session)?;
        session.history(HISTORY)?.iter().for_each(show);
    }

    let (sender, inputs) = mpsc::channel();
    spawn_reader(sender.clone());
    spawn_receiver(&session, sender);

    let mut offline = false;
    loop {
        // Before waiting, so that the first messages leave immediately.
        match session.flush() {
            Ok(()) if offline => {
                println!("* Connected again");
                offline = false;
            }
            Err(error) if !offline => {
                println!("* Not sent, will retry: {error}");
                offline = true;
            }
            _ => {}
        }
        match inputs.recv_timeout(Duration::from_secs(2)) {
            Ok(Input::Line(line)) if line.trim().is_empty() => {}
            Ok(Input::Line(line)) => {
                if let Err(error) = session.write(&line) {
                    println!("* Not sent: {error}");
                }
            }
            Ok(Input::Envelope(id, payload, processed)) => {
                let result = session.receive(id, &payload);
                let _ = processed.send(result.is_ok());
                match result {
                    Ok(Some(Event::Connected(_))) => announce(&mut session)?,
                    Ok(Some(Event::Message(_, content))) => show_received(&content),
                    Ok(Some(Event::Refused(error))) => {
                        println!("* Ignored an invalid message: {error}");
                    }
                    Ok(_) => {}
                    Err(error) => println!("* Cannot save a message, will retry: {error}"),
                }
            }
            Ok(Input::Closed) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    let unsent = session.unsent()?;
    if unsent > 0 {
        println!("* Not sent yet: {unsent}. They will leave when you reopen the conversation.");
    }
    Ok(())
}

fn parse_relay(text: &str) -> Result<RelayAddress, &'static str> {
    text.parse()
        .map_err(|_| "copy the whole address printed by the relay: <key>@<host>:<port>")
}

fn default_folder() -> Result<PathBuf> {
    let base = match std::env::var_os("XDG_DATA_HOME") {
        Some(base) => PathBuf::from(base),
        None => std::env::home_dir()
            .context("no home folder: use --data")?
            .join(".local/share"),
    };
    Ok(base.join("tacita"))
}

/// Opens the database, or creates it if `create` is set.
fn open_client(folder: &Path, create: bool) -> Result<Client> {
    let path = folder.join("tacita.db");
    let exists = path.exists();
    anyhow::ensure!(
        exists || create,
        "there is nothing in {}: use `invite` or `join` first",
        folder.display()
    );
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    // The contents are encrypted, but other users have no business here anyway.
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(folder)
        .with_context(|| format!("cannot create {}", folder.display()))?;

    let passphrase = if exists {
        ask("Passphrase: ")?
    } else {
        println!("Choose a passphrase. It protects the messages on this computer.");
        println!("There is no way to recover them if you forget it.");
        let passphrase = ask("New passphrase: ")?;
        anyhow::ensure!(passphrase == ask("Again: ")?, "they are different");
        passphrase
    };
    let store = Store::open(&path, &Secret::Passphrase(passphrase))?;
    Ok(Client::open(store)?)
}

/// Asks without showing what is typed. Scripts can give it as a line of input.
fn ask(prompt: &str) -> Result<String> {
    if std::io::stdin().is_terminal() {
        Ok(rpassword::prompt_password(prompt)?)
    } else {
        read_line()
    }
}

fn read_line() -> Result<String> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

fn announce(session: &mut Session) -> Result<()> {
    println!("* Conversation ready. Check that both screens show the same two codes:");
    println!("    you:  {}", code(&session.identity()?));
    if let Some(peer) = session.peer()? {
        println!("    them: {}", code(&peer));
    }
    println!("* Write a message and press Enter. Ctrl+D to quit.");
    Ok(())
}

fn show(message: &Message) {
    match &message.content {
        Content::Text(text) if message.outgoing => println!("  {}", printable(text)),
        content => show_received(content),
    }
}

fn show_received(content: &Content) {
    if let Content::Text(text) = content {
        println!("> {}", printable(text));
    }
}

fn code(identity: &Identity) -> String {
    let groups = identity.as_bytes().chunks(4);
    let groups = groups.map(|g| g.iter().map(|b| format!("{b:02x}")).collect::<String>());
    groups.collect::<Vec<_>>().join(" ")
}

/// Control characters from a stranger could otherwise rewrite the terminal.
fn printable(text: &str) -> String {
    let hidden =
        |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    text.chars()
        .map(|c| if hidden(c) { '\u{fffd}' } else { c })
        .collect()
}

fn spawn_reader(sender: Sender<Input>) {
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if sender.send(Input::Line(line)).is_err() {
                return;
            }
        }
        let _ = sender.send(Input::Closed);
    });
}

/// Fetches envelopes one at a time and confirms each only after it is processed.
fn spawn_receiver(session: &Session, sender: Sender<Input>) {
    let (relay, queue, key) = session.receiver();
    thread::spawn(move || {
        loop {
            match relay.fetch(queue, key) {
                Ok(Some((id, payload))) => {
                    let (processed, wait) = mpsc::sync_channel(1);
                    if sender
                        .send(Input::Envelope(id, payload, processed))
                        .is_err()
                    {
                        return;
                    }
                    match wait.recv() {
                        Ok(true) => {}
                        Ok(false) => {
                            // Still on the relay, so it comes back.
                            thread::sleep(Duration::from_secs(2));
                            continue;
                        }
                        Err(_) => return,
                    }
                    // If this fails the envelope comes back and is recognised.
                    let _ = relay.confirm(queue, key, id);
                }
                Ok(None) => {}
                Err(_) => {
                    // The relay may have restarted and forgotten the queue.
                    thread::sleep(Duration::from_secs(2));
                    let _ = relay.create_queue(queue, key);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::printable;

    #[test]
    fn hides_terminal_control_characters() {
        assert_eq!(printable("ciao è 🤫"), "ciao è 🤫");
        assert_eq!(
            printable("a\x1b[2Jb\rc\u{202e}d"),
            "a\u{fffd}[2Jb\u{fffd}c\u{fffd}d"
        );
    }
}
