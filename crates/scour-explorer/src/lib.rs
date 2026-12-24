//! A file manager's model: where each pane is and what it shows, an archive
//! walked like a folder, tabs and a second pane, the places kept, and the work
//! done on files — copied, moved, renamed, binned and brought back, deleted.
//! Nothing here draws; a face does.

mod bin;
mod bookmarks;
mod desk;
mod entry;
mod inside;
mod order;
mod pane;
mod place;
mod space;
mod work;

pub use bin::{Bin, Binned};
pub use bookmarks::{Bookmark, Bookmarks};
pub use desk::Desk;
pub use entry::{Entry, read_folder};
pub use inside::{browsable, children as archive_children};
pub use order::{Sort, natural, order};
pub use pane::{Opened, Pane};
pub use place::Place;
pub use space::{Space, Weight, space, weigh};
pub use work::{Conflict, Progress, Report, copy, delete, move_to, new_folder, rename};
