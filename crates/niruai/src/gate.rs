//! The send gate every app's ASSIST shares (NIRUDAW, NIRUMASTERLAB): the
//! one way a request leaves the machine. It refuses while the module is
//! off or on MANUAL (before any adapter is made, so no key is read and no
//! program starts), refuses a model that lacks what the exchange needs,
//! holds a paid request to the monthly cap (its estimate) and counts what
//! it cost afterwards.
use crate::exchange::{Client, Error, ErrorKind, Exchange, Reply};
use crate::ledger::{self, Ledger};
use crate::models::ModelEntry;

/// What the gate needs to know about the app's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gate {
    /// The module is on and not on MANUAL.
    pub active: bool,
    /// The most a calendar month may cost (USD); None: no cap set.
    pub monthly_cap: Option<f64>,
}

/// Whether requests to this entry are paid per request (counted against
/// the monthly cap): API models; not agent programs (the subscription
/// pays) or the mock.
pub fn is_paid(entry: &ModelEntry) -> bool {
    entry.provider.api().is_some()
}

/// The gate's checks before anything is made: on, and the model can take
/// the exchange.
pub fn check(gate: Gate, entry: &ModelEntry, ex: &Exchange) -> Result<(), Error> {
    if !gate.active {
        return Err(Error::new(ErrorKind::Off, "ASSIST is off"));
    }
    let missing = entry.caps.missing(&ex.needs());
    if !missing.is_empty() {
        return Err(Error::new(
            ErrorKind::Unsupported,
            format!("{} has no {}", entry.name, missing.join(", ")),
        ));
    }
    Ok(())
}

/// Send after [`check`]: the cap (for a paid entry) before the adapter is
/// made, then the request, then its cost counted in `ledger`.
pub fn send_counted(
    gate: Gate,
    entry: &ModelEntry,
    ex: &Exchange,
    ledger: &Ledger,
    make: impl FnOnce() -> Result<Box<dyn Client>, Error>,
) -> Result<Reply, Error> {
    let month = ledger::this_month();
    let paid = is_paid(entry);
    if paid {
        // Before the adapter is made: no key is read for a request the
        // cap refuses.
        ledger.check(
            gate.monthly_cap,
            crate::chat::estimate_cost(&entry.caps, ex),
            &month,
        )?;
    }
    let reply = make()?.send(ex)?;
    if paid {
        if let Some(c) = reply.cost {
            // A failed write must not lose the answer; the next check
            // reads what is there.
            let _ = ledger.record(&month, c, &entry.name, &ex.task);
        }
    }
    Ok(reply)
}

/// [`check`] and [`send_counted`] in one.
pub fn send(
    gate: Gate,
    entry: &ModelEntry,
    ex: &Exchange,
    ledger: &Ledger,
    make: impl FnOnce() -> Result<Box<dyn Client>, Error>,
) -> Result<Reply, Error> {
    check(gate, entry, ex)?;
    send_counted(gate, entry, ex, ledger, make)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::{Fixture, MockProvider};
    use crate::models::{Caps, Provider};

    fn entry(provider: Provider) -> ModelEntry {
        let mut e = ModelList::parse(
            "schema = 1\n[[model]]\nname = \"M\"\nprovider = \"anthropic\"\nmodel_id = \"m\"\nprice_in = 3.0\nprice_out = 15.0\n",
        )
        .unwrap()
        .models
        .remove(0);
        e.provider = provider;
        e
    }

    use crate::models::ModelList;

    fn mock() -> Box<dyn Client> {
        let f = Fixture::parse(
            r#"{"schema_version":1,"replies":[{"text":"ok","usage":{"input_tokens":1000,"output_tokens":1000}}]}"#,
        )
        .unwrap();
        Box::new(MockProvider::new(
            "M",
            Caps {
                text: true,
                price_in: Some(3.0),
                price_out: Some(15.0),
                ..Caps::default()
            },
            f,
        ))
    }

    #[test]
    fn off_refuses_before_anything_is_made() {
        let dir = std::env::temp_dir().join(format!("niruai-gate-{}", std::process::id()));
        let ledger = Ledger::open(&dir);
        let e = entry(Provider::Anthropic);
        let ex = Exchange::new("master", "s").user("u");
        let mut made = false;
        let r = send(Gate::default(), &e, &ex, &ledger, || {
            made = true;
            Ok(mock())
        });
        assert_eq!(r.unwrap_err().kind, ErrorKind::Off);
        assert!(!made);
        // On: sent, and the paid answer is counted.
        let on = Gate {
            active: true,
            monthly_cap: Some(5.0),
        };
        let r = send(on, &e, &ex, &ledger, || Ok(mock())).unwrap();
        assert_eq!(r.text, "ok");
        assert!(ledger.total(&ledger::this_month()) > 0.0);
        // A spent cap refuses before the adapter is made.
        let tight = Gate {
            active: true,
            monthly_cap: Some(0.000_001),
        };
        let mut made = false;
        let r = send(tight, &e, &ex, &ledger, || {
            made = true;
            Ok(mock())
        });
        assert_eq!(r.unwrap_err().kind, ErrorKind::Budget);
        assert!(!made);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
