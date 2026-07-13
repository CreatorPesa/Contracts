use soroban_sdk::{contractevent, Address, String};

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreatorRegistered {
    #[topic]
    pub channel_id: String,
    pub wallet: Address,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifierRotated {
    #[topic]
    pub previous: Address,
    pub new: Address,
}
