//! What a connection holds of the relay's admission while it lasts, each
//! given back when it is dropped: a connection's slot, and a refusal's
//! slot among those being told.

use super::{Admission, Ended, Limit, Proof};
use crate::server::fair_pool::Entry;
use crate::server::limits::Limits;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A connection's admission slot: it counts among the relay's connections
/// and in each of its ranges, among the unproved until it proves a key,
/// then among the proved, quiet place or not, until it is dropped.
pub(crate) struct AdmissionSlot {
    admission: Arc<Mutex<Admission>>,
    entry: Entry,
}

impl AdmissionSlot {
    /// Let in a new connection from `address`: its slot, and what resolves
    /// if it is ended to make room for another; or the limit that turned it
    /// away.
    pub fn take(
        admission: &Arc<Mutex<Admission>>,
        address: IpAddr,
        limits: &Limits,
    ) -> Result<(AdmissionSlot, Ended), Limit> {
        let (entry, ended) = admission.lock().unwrap().arrive(address, limits, Instant::now())?;
        Ok((AdmissionSlot { admission: admission.clone(), entry }, ended))
    }

    /// [`AdmissionSlot::take`], for a connection that is told why if it is
    /// turned away (the refusals told have room for it): under the same
    /// lock, a slot to tell it, if it may be told ([`Admission::tell`]),
    /// with the limit that turned it away.
    pub fn take_or_tell(
        admission: &Arc<Mutex<Admission>>,
        address: IpAddr,
        limits: &Limits,
    ) -> Result<(AdmissionSlot, Ended), Refusal> {
        let now = Instant::now();
        let mut admitting = admission.lock().unwrap();
        match admitting.arrive(address, limits, now) {
            Ok((entry, ended)) => Ok((AdmissionSlot { admission: admission.clone(), entry }, ended)),
            Err(limit) => {
                let told = admitting.tell(address, limits, now);
                Err(Refusal { limit, telling: told.then(|| TellingSlot { admission: admission.clone(), address }) })
            }
        }
    }

    /// It proved a key: whether it counts among the proved from now on.
    pub fn prove(&self, limits: &Limits) -> Proof {
        self.admission.lock().unwrap().prove(self.entry, limits)
    }

    /// It proved a key and takes over the place the connection whose slot
    /// is `old` holds ([`Admission::prove_in_place_of`]).
    pub fn prove_in_place_of(&self, old: Entry, limits: &Limits) -> Proof {
        self.admission.lock().unwrap().prove_in_place_of(self.entry, old, limits, Instant::now())
    }

    /// Its entry in the admission.
    pub fn entry(&self) -> Entry {
        self.entry
    }

    /// The place it holds went quiet, its holder last heard `since`: from
    /// now on it may be ended to make room for an arrival while its range
    /// is over its fair share ([`Admission::go_quiet`]).
    pub fn go_quiet(&self, since: Instant) {
        self.admission.lock().unwrap().go_quiet(self.entry, since);
    }
}

impl Drop for AdmissionSlot {
    fn drop(&mut self) {
        self.admission.lock().unwrap().leave(self.entry, Instant::now());
    }
}

/// A connection turned away over TCP: the limit that turned it away, and
/// a slot to tell it so, if it may be told.
pub(crate) struct Refusal {
    pub limit: Limit,
    pub telling: Option<TellingSlot>,
}

/// A slot among the refusals told to a range, given back when dropped.
pub(crate) struct TellingSlot {
    admission: Arc<Mutex<Admission>>,
    address: IpAddr,
}

impl Drop for TellingSlot {
    fn drop(&mut self) {
        self.admission.lock().unwrap().ranges.release_telling(self.address, Instant::now());
    }
}
