use std::fs::DirBuilder;
use std::io::{BufRead, IsTerminal};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use tacita_core::address::RelayAddress;
use tacita_core::client::{Client, Event, Message};
use tacita_core::content::Content;
use tacita_core::device::{ConversationId, Identity};
use tacita_core::invite::Invite;
use tacita_core::store::{Secret, Store};
use tacita_net::messenger::{Messenger, Update};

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
    /// Delete the saved conversation, or the unused invite. The other side is told.
    Delete,
}

enum Input {
    Line(String),
    Closed,
    Update(Update),
}

const CLOSED: &str = "* The other side has deleted this conversation. Nothing more can be sent";

fn main() -> Result<()> {
    let args = Args::parse();
    let folder = match args.data {
        Some(folder) => folder,
        None => default_folder()?,
    };
    let (sender, inputs) = mpsc::channel();
    let start = |create| {
        let sender = sender.clone();
        let on_update = move |update| {
            let _ = sender.send(Input::Update(update));
        };
        let messenger = Messenger::start(open_client(&folder, create)?, on_update)?;
        ensure!(
            create == messenger.with_client(Client::chats)?.is_empty(),
            if create {
                "there is already a conversation here: use `open`, or another folder with --data"
            } else {
                "there is no conversation here yet: use `invite` or `join`"
            }
        );
        Ok(messenger)
    };
    let messenger = match args.command {
        Command::Invite { relay } => {
            let messenger = start(true)?;
            messenger.invite(&relay)?;
            messenger
        }
        Command::Join { relay, invite } => {
            let messenger = start(true)?;
            let invite = match invite {
                Some(invite) => invite,
                None => {
                    println!("Paste the invite:");
                    read_line()?
                }
            };
            let invite: Invite = invite.trim().parse().context("the invite is not valid")?;
            messenger.accept(&invite, &relay)?;
            messenger
        }
        Command::Open => start(false)?,
        Command::Delete => {
            let messenger = start(false)?;
            for chat in messenger.with_client(Client::chats)? {
                messenger.delete_chat(chat.queue)?;
            }
            println!("* Deleted from this computer");
            return finish_sending(&messenger);
        }
    };

    if let Some(invite) = messenger.with_client(Client::invites)?.pop() {
        println!("Send this invite to one person. It works once:\n\n{invite}\n");
        if let Some(code) = tacita_qr::Code::new(&invite.to_string()) {
            println!("A phone can scan it instead. If it does not fit, enlarge the window:\n");
            println!("{code}");
        }
        println!("Waiting for them to join...");
    }
    if let Some(conversation) = conversation(&messenger)? {
        announce(&messenger, &conversation)?;
        let history = messenger.with_client(|client| client.history(&conversation, HISTORY))?;
        history.iter().for_each(show);
        if messenger
            .with_client(Client::chats)?
            .iter()
            .any(|chat| chat.closed)
        {
            println!("{CLOSED}");
        }
    }
    spawn_reader(sender);
    for input in inputs {
        match input {
            Input::Closed => break,
            Input::Line(line) if line.trim().is_empty() => {}
            Input::Line(line) => {
                let chat = messenger.with_client(Client::chats)?.pop();
                let chat = chat.context("the conversation is gone")?;
                match messenger.write(chat.queue, &line) {
                    Err(error) => println!("* Not sent: {error}"),
                    Ok(()) if chat.connected => {}
                    Ok(()) => println!("* It will be sent when they join"),
                }
            }
            Input::Update(update) => match update {
                Update::Received(Event::Connected(conversation)) => {
                    announce(&messenger, &conversation)?;
                }
                Update::Received(Event::Message(_, content)) => show_received(&content),
                Update::Received(Event::Closed(_)) => println!("{CLOSED}"),
                Update::Received(Event::Refused(error)) => {
                    println!("* Ignored an invalid message: {error}");
                }
                Update::MissedCall(_) => show_call(),
                // They only follow a call that this program has started or answered.
                Update::Call(_) | Update::Voice(..) | Update::Picture(..) => {}
                Update::Received(_) | Update::Sent => {}
                Update::Offline(error) => println!("* Offline, will retry: {error}"),
                Update::Online => println!("* Connected again"),
                Update::NotSaved(error) => {
                    println!("* Cannot save a message, will retry: {error}");
                }
            },
        }
    }
    finish_sending(&messenger)
}

/// Gives the last messages a moment to leave.
fn finish_sending(messenger: &Messenger) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let unsent = messenger.with_client(Client::unsent)?;
        let deleting = !messenger.with_client(Client::queues_to_delete)?.is_empty();
        if unsent == 0 && !deleting {
            return Ok(());
        }
        if Instant::now() > deadline {
            if deleting {
                println!("* The relay does not know yet. Repeat this when it can be reached.");
            } else {
                println!("* Not sent yet: {unsent}. They leave when you reopen the conversation.");
            }
            return Ok(());
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn conversation(messenger: &Messenger) -> Result<Option<ConversationId>> {
    Ok(messenger.with_client(Client::conversations)?.pop())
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
    ensure!(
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
        ensure!(passphrase == ask("Again: ")?, "they are different");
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

fn announce(messenger: &Messenger, conversation: &ConversationId) -> Result<()> {
    let you = messenger.with_client(Client::identity)?;
    let them = messenger.with_client(|client| client.peer(conversation))?;
    println!("* Conversation ready. Check that both screens show the same two codes:");
    println!("    you:  {}", code(&you));
    println!("    them: {}", code(&them));
    println!("* Write a message and press Enter. Ctrl+D to quit.");
    Ok(())
}

fn show(message: &Message) {
    match message.content.body() {
        Content::Text(text) if message.outgoing => println!("  {}", printable(text)),
        _ if message.outgoing => {}
        content => show_received(content),
    }
}

fn show_call() {
    println!("* Called you, which only the app can answer");
}

fn show_received(content: &Content) {
    match content.body() {
        Content::Text(text) => println!("> {}", printable(text)),
        Content::Media(media) => {
            println!("* Sent you a file, which only the app can show");
            if !media.about.caption.is_empty() {
                println!("> {}", printable(&media.about.caption));
            }
        }
        Content::Once(..) | Content::Spent(_) => {
            println!("* Sent you a photo to open once, which only the app can show");
        }
        Content::Poll(poll) => {
            println!("* Asks, and only the app can answer:");
            println!("> {}", printable(poll.question()));
            for option in poll.options() {
                println!("  - {}", printable(option));
            }
        }
        Content::Later => println!("* Sent you something that only a later version can show"),
        Content::CallRecord(_) | Content::GroupCallRecord(_) => show_call(),
        _ => {}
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
