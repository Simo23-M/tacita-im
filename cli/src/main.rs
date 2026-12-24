use std::io::BufRead;
use std::sync::mpsc::{self, RecvTimeoutError, Sender, SyncSender};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tacita_cli::relay::Relay;
use tacita_cli::session::{Event, Session};
use tacita_core::delivery::EnvelopeId;
use tacita_core::device::Identity;
use tacita_core::invite::Invite;

/// Development client: one conversation, forgotten on exit. Not audited.
#[derive(Parser)]
#[command(name = "tacita", version)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print an invite and wait for someone to join.
    Invite {
        /// Written the same way on both computers, such as 192.168.1.10:8080.
        #[arg(long)]
        relay: String,
    },
    /// Join the conversation offered by an invite.
    Join {
        #[arg(long)]
        relay: String,
        /// The invite. If missing, it is read from the first line of input.
        invite: Option<String>,
    },
}

enum Input {
    Line(String),
    Closed,
    /// The receiving thread waits for an answer before confirming.
    Envelope(EnvelopeId, Vec<u8>, SyncSender<()>),
}

fn main() -> Result<()> {
    let mut session = match Args::parse().command {
        Command::Invite { relay } => {
            let (session, invite) = Session::invite(Relay::new(&relay))?;
            println!("Send this invite to one person. It works once:\n\n{invite}\n");
            println!("Waiting for them to join...");
            session
        }
        Command::Join { relay, invite } => {
            let invite = match invite {
                Some(invite) => invite,
                None => {
                    println!("Paste the invite:");
                    let mut line = String::new();
                    std::io::stdin().read_line(&mut line)?;
                    line
                }
            };
            let invite: Invite = invite.trim().parse().context("the invite is not valid")?;
            let session = Session::join(Relay::new(&relay), &invite)?;
            announce(&session, session.peer().as_ref());
            session
        }
    };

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
                match session.receive(id, &payload) {
                    Ok(Some(Event::Connected(peer))) => announce(&session, Some(&peer)),
                    Ok(Some(Event::Text(text))) => println!("> {}", printable(&text)),
                    Ok(None) => {}
                    Err(error) => println!("* Ignored an invalid message: {error}"),
                }
                let _ = processed.send(());
            }
            Ok(Input::Closed) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    if session.unsent() > 0 {
        println!("* {} messages were never sent", session.unsent());
    }
    Ok(())
}

fn announce(session: &Session, peer: Option<&Identity>) {
    println!("* Conversation ready. Check that both screens show the same two codes:");
    println!("    you:  {}", code(&session.identity()));
    if let Some(peer) = peer {
        println!("    them: {}", code(peer));
    }
    println!("* Write a message and press Enter. Ctrl+D to quit.");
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
                        || wait.recv().is_err()
                    {
                        return;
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
