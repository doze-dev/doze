//! A doze stack's container is put to sleep, woken, turned off and turned on the stack's way: Sleep now, `z`, Wake,
//! Turn off, Turn on, its switch, Space and ⌘K ask the stack's daemon, as the moon on the stack's own instance page asks it ([`crate::act::Acts::verb`]: its question
//! first when one is due, a look at the port before a wake), never the engine behind the stack's back. Which asks go
//! there is doze-desk's ([`doze_desk::Hub::stack_route`]).

use doze_containers_view::stack::StackVerb;
use doze_control::Verb;
use doze_desk::Hub;
use doze_desk::containers::Ask;
use gpui::App;

/// Sends `ask` on the container `target` to its stack's daemon when a doze stack owns it, or says why not (doze is
/// not running that stack: nothing is sent). `false`: it is the engine's to do.
pub(crate) fn to_stack(hub: &Hub, ask: Ask, target: &str, cx: &mut App) -> bool {
    let Some(route) = hub.stack_route(ask, target) else {
        return false;
    };
    // Routed or not, a stack's own container is never asked of the engine from here.
    let Some(acts) = crate::act::acts(cx) else {
        return true;
    };
    acts.update(cx, |a, cx| match route {
        Ok((key, r)) => {
            let verb = match r.verb {
                StackVerb::Sleep => Verb::Sleep,
                StackVerb::Wake => Verb::Wake,
                StackVerb::Off => Verb::Off,
                StackVerb::On => Verb::On,
            };
            a.verb(&key, &r.block, verb, cx);
        }
        Err(said) => a.say(said, true, cx),
    });
    true
}
