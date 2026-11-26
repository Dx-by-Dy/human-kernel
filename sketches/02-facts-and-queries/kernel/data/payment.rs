//! A payment at the payment provider, as far as this sketch needs it (R-SUB-9).

use alloc::string::String;
use hk::{Key, Value, Witness};
use serde::{Deserialize, Serialize};

use super::keys::User;

/// The provider's payment ID. The name of the payment record: a webhook finds the
/// record by it (R-SUB-9).
#[derive(Clone, Serialize, Deserialize)]
#[serde(from = "String")]
pub struct ProviderPaymentId(String);
impl Value for ProviderPaymentId {}

impl ProviderPaymentId {
    // review: construction. The provider's ID is taken as it comes.
    pub fn decode(raw: String) -> Self {
        Self(raw)
    }
}

// review: construction. Restoring from storage goes through the decoder (D58).
impl From<String> for ProviderPaymentId {
    fn from(raw: String) -> Self {
        Self::decode(raw)
    }
}

/// What the subscription machine asked the provider for: who pays. Command data of
/// that machine (not in this sketch). The executor that created the payment hands it
/// back with the provider's ID, so the shell cannot link a payment to a user of its own
/// choice: it has no way to build one.
#[derive(Serialize, Deserialize)]
pub struct PaymentOrder {
    payer: Key<User>,
}
impl Witness for PaymentOrder {}

impl PaymentOrder {
    /// A checkout for scenarios; the real one is built by the subscription machine.
    #[cfg(test)]
    pub(crate) fn for_scenario(payer: Key<User>) -> Self {
        Self { payer }
    }
}

/// What a webhook says: status, amount, currency. The adapter turns the webhook into
/// it one to one, without conditions (ARCHITECTURE, section 4); the subscription
/// machine judges it (R-SUB-4, R-SUB-10, R-SUB-13).
#[derive(Serialize, Deserialize)]
pub struct PaymentReport {
    id: ProviderPaymentId,
    // status, amount, currency: decoded by the kernel, not shown
}
impl Value for PaymentReport {}

impl PaymentReport {
    pub fn id(&self) -> &ProviderPaymentId {
        &self.id
    }

    /// A webhook for scenarios; the real one is decoded from the webhook body, with
    /// its status and amount, which the sketch does not show.
    #[cfg(test)]
    pub(crate) fn for_scenario(id: ProviderPaymentId) -> Self {
        Self { id }
    }
}

/// The payment record tells the payer's subscription what the provider reported, once.
/// A witness, so the shell cannot activate a subscription on its own.
#[derive(Serialize, Deserialize)]
pub struct PaymentNotice {
    payer: Key<User>,
    // Judged by the subscription machine (R-SUB-4, R-SUB-10, R-SUB-13), which is not in
    // this sketch; its stand-in only keeps notices.
    #[allow(dead_code)]
    report: PaymentReport,
}
impl Witness for PaymentNotice {}

impl PaymentNotice {
    pub(crate) fn new(order: &PaymentOrder, report: PaymentReport) -> Self {
        Self { payer: order.payer, report }
    }

    pub(crate) fn payer(&self) -> Key<User> {
        self.payer
    }
}
