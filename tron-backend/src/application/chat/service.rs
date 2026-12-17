include!("service/foundation.inc");
pub mod management;
include!("service/sessions.inc");
include!("service/branch.inc");
include!("service/messages.inc");
include!("service/artifacts.inc");
include!("service/plan.inc");
include!("service/validation.inc");

mod workspace_cleanup;

include!("service/application_context.inc");

include!("service/composer_input.inc");

mod history_deletion;
