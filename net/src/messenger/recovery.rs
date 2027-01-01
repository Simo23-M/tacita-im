//! Creating a recovery key, keeping its backup up to date, and using it. See ADR 0042.

use std::sync::Arc;

use tacita_core::client::Client;
use tacita_core::recovery::RecoveryKey;

use super::{Error, Messenger, Result, Shared};
use crate::relay::{self, Connection};

impl Messenger {
    /// A new recovery key, to show once: nothing here remembers it. The one from before, if
    /// any, stops working. Changes nothing if the relay does not answer.
    pub fn create_recovery(&self) -> Result<RecoveryKey> {
        let new = self.with_client(Client::new_recovery)?;
        Connection::new(&new.saving.relay).save_recovery(&new.saving)?;
        self.with_client(|client| client.recovery_created(&new))?;
        self.0.alarm.ring();
        Ok(new.key)
    }

    /// Becomes the user that a recovery key is of. See [`Client::recover`].
    pub fn recover(&self, key: &RecoveryKey) -> Result<()> {
        let global = self.with_client(|client| Ok(client.global().cloned()))?;
        let relay = global.ok_or(tacita_core::Error::NoUser)?;
        let record = Connection::new(&relay).find_name(key.place(&relay)?)?;
        let record = record.ok_or(tacita_core::Error::UnknownRecovery)?;
        self.with_client(|client| client.recover(key, &record))?;
        self.0.receive_on_new()?;
        // The relay is told in the background, also if it takes more than once.
        self.0.alarm.ring();
        Ok(())
    }
}

impl Shared {
    /// Tells the relay what has changed in the backup, and which ones it can delete.
    pub(super) fn save_recovery(self: &Arc<Self>) -> Result<()> {
        if let Some(saving) = self.with_client(Client::recovery_to_save)? {
            match Connection::new(&saving.relay).save_recovery(&saving) {
                Ok(()) => self.with_client(|client| client.recovery_saved(&saving))?,
                Err(relay::Error::Taken) => {
                    self.with_client(|client| client.recovery_moved(&saving))?;
                    self.received(tacita_core::client::Event::Synced);
                }
                Err(error) => return Err(Error::from(error)),
            }
        }
        for forgetting in self.with_client(Client::recoveries_to_forget)? {
            Connection::new(&forgetting.relay).forget_recovery(&forgetting)?;
            self.with_client(|client| client.recovery_forgotten(&forgetting))?;
        }
        Ok(())
    }
}
