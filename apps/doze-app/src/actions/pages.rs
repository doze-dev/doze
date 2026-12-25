//! The rows of the Library, a stack's page and its Grid (M1 steps 1.1, 1.2, 1.4), beside the shell's. The keys are
//! Go's (docs/port/app/PLAN.md §2.10). The verbs act through `crate::act` (M2).

use super::*;

macro_rules! row {
    ($label:literal, $what:literal, $a:expr, [$($k:literal),*], $scope:ident, $menu:expr, $pal:literal, $built:literal) => {
        Spec {
            label: $label,
            what: $what,
            make: || Box::new($a),
            keys: &[$($k),*],
            scope: Scope::$scope,
            menu: $menu,
            palette: $pal,
            built: $built,
        }
    };
}

use MenuName::View;

gpui::actions!(
    doze,
    [
        /// A container's shell: copy the selection.
        ShellCopy,
        /// A container's shell: paste (bracketed when the program asked).
        ShellPaste,
        /// A container's shell: forget the scrollback and clear the screen above the prompt.
        ShellClear,
        /// A container's shell: Escape goes to the shell, not back to the list.
        ShellEscape,
    ]
);

/// The pages' rows.
#[rustfmt::skip]
pub(crate) const PAGES: &[Spec] = &[
    row!("Open the stack", "its page", OpenStack, ["enter"], Library, None, false, true),
    row!("Stack above", "move", MoveUp, ["up", "k"], Library, None, false, true),
    row!("Stack below", "move", MoveDown, ["down", "j"], Library, None, false, true),
    row!("Up or down", "the stack's switch", ToggleStack, ["space"], Library, None, false, true),
    row!("Sleep everything", "in the stack selected; its daemon stays up", SleepStack, ["s"], Library, None, false, true),
    row!("Remove from doze…", "stops it; every file stays", RemoveStack, ["backspace"], Library, None, false, true),
    row!("Service above", "move", MoveUp, ["up", "k"], Overview, None, false, true),
    row!("Service below", "move", MoveDown, ["down", "j"], Overview, None, false, true),
    row!("Tile left", "move", MoveLeft, ["left"], Overview, None, false, true),
    row!("Tile right", "move", MoveRight, ["right"], Overview, None, false, true),
    row!("Filter", "the services", FilterRows, ["/"], Overview, None, true, true),
    row!("Copy the address", "of the one selected", CopyAddress, ["y"], Overview, None, true, true),
    row!("Open the service", "its page", OpenService, ["enter"], Overview, None, false, true),
    row!("Wake or sleep", "its switch", ToggleService, ["space"], Overview, None, false, true),
    row!("Up as last time", "a stopped stack", UpAsLastTime, ["u"], Overview, None, false, true),
    row!("Choose what starts…", "a stopped stack", ChooseStart, ["c"], Overview, None, false, true),
    row!("Row density", "compact, cosy, roomy", CycleDensity, [], Global, Some(View), true, true),
    row!("Cell above", "move", MoveUp, ["up", "k"], Grid, None, false, true),
    row!("Cell below", "move", MoveDown, ["down", "j"], Grid, None, false, true),
    row!("Cell left", "move", MoveLeft, ["left"], Grid, None, false, true),
    row!("Cell right", "move", MoveRight, ["right"], Grid, None, false, true),
    row!("Open what the cell names", "the service it needs", OpenService, ["enter"], Grid, None, false, true),
    row!("Open the row", "the service on the left", OpenRowService, ["o"], Grid, None, false, true),
    row!("Filter rows", "the services", FilterRows, ["/"], Grid, None, false, true),
    // The Containers tab's rows are the stack List's rows (storyboard app-06), so they answer the List's keys.
    row!("Container above", "move", MoveUp, ["up", "k"], Containers, None, false, true),
    row!("Container below", "move", MoveDown, ["down", "j"], Containers, None, false, true),
    row!("Filter", "the containers", FilterRows, ["/"], Containers, None, false, true),
    row!("Open the container", "its page", OpenService, ["enter"], Containers, None, false, true),
    row!("Start or stop", "its switch", ToggleService, ["space"], Containers, None, false, true),
    row!("Sleep now", "the selected or open container; a connection wakes it", super::SleepIt, ["z", "s"], Containers, None, false, true),
    row!("Its logs", "the selected container's", super::RowLogs, ["l"], Containers, None, false, true),
    row!("Copy the address", "of the one selected", CopyAddress, ["y"], Containers, None, false, true),
    row!("Open in the browser", "the selected container's address; any other is copied", super::OpenAddress, ["o"], Containers, None, false, true),
    row!("Restart it", "the selected container, when it is awake", super::RestartIt, ["r"], Containers, None, false, true),
    row!("Remove it…", "the selected container, with a moment to undo", RemoveStack, ["backspace"], Containers, None, false, true),
    // A container's Shell tab: every other key goes to the shell as a terminal sends it.
    row!("Copy", "the selection", ShellCopy, ["cmd-c"], Shell, None, false, true),
    row!("Paste", "into the shell", ShellPaste, ["cmd-v"], Shell, None, false, true),
    row!("Clear", "the scrollback, and the screen above the prompt", ShellClear, ["cmd-k"], Shell, None, false, true),
    row!("Escape", "goes to the shell", ShellEscape, ["escape"], Shell, None, false, true),
];
