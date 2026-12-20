mod alerts;
mod api;
mod certificate;
mod config;
mod history;
mod probe;
mod scheduler;
mod state;
#[cfg(test)]
mod tests;

pub use api::{public_routes, routes};
#[cfg(test)]
pub(crate) use certificate::provider;
pub use history::{prune, summary};
pub use scheduler::run;
pub use state::reevaluate;

use crate::{now, App, DAY};
use certificate::Certificate;
use config::Config;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqliteConnection, SqlitePool};

#[derive(Default)]
struct Observation {
    response: Option<i64>,
    code: Option<u16>,
    error: Option<&'static str>,
    records: Option<Vec<String>>,
    certificate: Option<Certificate>,
}
