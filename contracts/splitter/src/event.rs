use soroban_sdk::{contractevent, Address};

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitsConfigured {
    #[topic]
    pub creator: Address,
    pub share_count: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Distributed {
    #[topic]
    pub creator: Address,
    pub token: Address,
    pub amount: i128,
    pub depositor: Address,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitsRemoved {
    #[topic]
    pub creator: Address,
}
