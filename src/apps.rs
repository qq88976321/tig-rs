//! apps.c / apps.h — external helper applications (diff-highlight).

use crate::argv::Argv;
use crate::string::BString;

/// `struct app_external`: command and extra environment (`NAME=value` strings).
#[derive(Clone, Debug, Default)]
pub struct AppExternal {
    /// C `const char *argv[SIZEOF_ARG]` (empty when the application was not found).
    pub argv: Argv,
    /// C `char * const env[SIZEOF_ARG]`.
    pub env: Vec<BString>,
}

/// C `app_diff_highlight_load(query)`: locate diff-highlight (searched once, then cached).
pub fn app_diff_highlight_load(query: &[u8]) -> &'static AppExternal {
    todo!("app_diff_highlight_load")
}
