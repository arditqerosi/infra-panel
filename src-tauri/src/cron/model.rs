use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronJob {
    pub id: usize,
    pub schedule: String,
    pub command: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateCronJob {
    pub schedule: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCronJob {
    pub id: usize,
    pub schedule: String,
    pub command: String,
}
