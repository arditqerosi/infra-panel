//! Preview environments: temporary copies of a project, one for each branch. The cluster is the
//! only record of them: labels and annotations of their namespace.

pub mod branches;
pub mod commands;
pub mod copies;
pub mod files;
pub mod make;
pub mod name;
pub mod objects;
pub mod remove;
pub mod setup;
pub mod watch;

pub use commands::*;

/// The namespace of the login page, of the settings and of the passwords.
pub(crate) const HOME: &str = "previews";
const LOGIN: &str = "gate";
const COPY_ROLE: &str = "infra-panel-preview";
const STEPS: &str = "preview-steps";
const STEPS_ACCOUNT: &str = "preview-steps";

/// Labels. Only a namespace with the first one is a copy, so only such a one is ever deleted.
pub(crate) const PREVIEW: &str = "infra-panel/preview";
/// The project it is a copy of.
const OF: &str = "infra-panel/preview-of";
const STEPS_LABEL: &str = "infra-panel/preview-steps";

/// Annotations of the namespace.
const NAME: &str = "infra-panel/preview-name";
const BRANCH: &str = "infra-panel/preview-branch";
const VERSION: &str = "infra-panel/preview-version";
const HOST: &str = "infra-panel/preview-host";
const BY: &str = "infra-panel/preview-by";
const UNTIL: &str = "infra-panel/preview-until";
const PROBLEM: &str = "infra-panel/preview-problem";
/// The version whose steps all succeeded. The pod that proves it goes with its server.
const DONE: &str = "infra-panel/preview-done";
/// Somebody agreed that this copy gets the registry token.
const TOKEN: &str = "infra-panel/preview-token";

/// By digest: nobody can put another program behind the name.
const IMAGE_GATE: &str = "nginx:1.30-alpine@sha256:83cc137be6094da4a311e2882a048eb15d463ff06250f4c05dd611d27468bdce";
const IMAGE_TOOLS: &str = "dtzar/helm-kubectl:4.3.3@sha256:b59634a14004a56692a2e6d8f3946883f05eb33e9a1f57d12f54c57c9e727bbf";

const GRANT: &str = "Bind the optional role `infra-panel-previews` from deploy/panel-rbac.yaml, and read its comment first.";
