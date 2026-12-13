//! Pages of the interface, one module per area.

mod account;
mod board;
mod card;
mod drafts;
mod login;
mod project;
mod projects;
mod users;

pub use account::AccountPage;
pub use board::BoardPage;
pub use card::CardPage;
pub use drafts::DraftsPage;
pub use login::{LoginPage, SetupPage};
pub use project::{ContextPage, HistoryPage, ImportPage, ProjectLayout, ScopePage, SettingsPage};
pub use projects::ProjectsPage;
pub use users::UsersPage;
