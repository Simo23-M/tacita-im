use tacita_core::Result;
use tacita_core::address::RelayAddress;
use tacita_core::device::{ConversationId, Device, Identity};
use tacita_core::store::{Secret, Store, Transaction};

#[allow(dead_code, reason = "each test file uses some of these")]
pub fn relay(host: &str) -> RelayAddress {
    RelayAddress::new([1; 32], host).unwrap()
}

/// A [`Device`] with its own database. Each call is a separate transaction and
/// reads everything back, so every test also checks that state is saved.
pub struct TestDevice(Store);

#[allow(dead_code, reason = "each test file uses some of these")]
impl TestDevice {
    pub fn new() -> Result<Self> {
        Store::in_memory().map(Self)
    }

    /// Works on a file, so that it can be copied.
    pub fn open(path: &std::path::Path) -> Result<Self> {
        Store::open(path, &Secret::Key([7; 32])).map(Self)
    }

    fn with<T>(&mut self, work: impl FnOnce(&Device) -> Result<T>) -> Result<T> {
        self.0
            .transaction(|db: &Transaction| work(&Device::open(db)?))
    }

    pub fn identity(&mut self) -> Identity {
        self.with(|device| Ok(device.identity())).unwrap()
    }

    pub fn key_package(&mut self) -> Result<Vec<u8>> {
        self.with(|device| device.key_package())
    }

    pub fn start_conversation(
        &mut self,
        expected: &Identity,
        key_package: &[u8],
    ) -> Result<(ConversationId, Vec<u8>)> {
        self.with(|device| device.start_conversation(expected, key_package))
    }

    pub fn join(&mut self, welcome: &[u8]) -> Result<ConversationId> {
        self.with(|device| device.join(welcome))
    }

    pub fn peer(&mut self, conversation: &ConversationId) -> Result<Identity> {
        self.with(|device| device.peer(conversation))
    }

    pub fn encrypt(&mut self, conversation: &ConversationId, text: &[u8]) -> Result<Vec<u8>> {
        self.with(|device| device.encrypt(conversation, text))
    }

    pub fn decrypt(&mut self, conversation: &ConversationId, message: &[u8]) -> Result<Vec<u8>> {
        self.with(|device| device.decrypt(conversation, message))
    }
}
