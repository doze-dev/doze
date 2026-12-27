//! `org.kde.StatusNotifierItem`: the item's properties, read out of the [`Face`](super::Face).

use std::collections::HashMap;

use zbus::zvariant::{ObjectPath, StructureBuilder, Value};

use super::{Shared, menu, picture};

pub(super) const PATH: &str = "/StatusNotifierItem";
pub(super) const FACE: &str = "org.kde.StatusNotifierItem";
pub(super) const MENU_PATH: &str = "/StatusNotifierItem/Menu";
pub(super) const MENU: &str = "com.canonical.dbusmenu";

/// The item's properties, all of them (a desktop reads them together).
pub(super) fn props(s: &Shared) -> HashMap<&'static str, Value<'static>> {
    let (icon, tooltip) = {
        let f = s.face();
        (f.icon, f.tooltip.clone())
    };
    let none = || Value::Array(picture::array(&[]));
    // Its icon (a name, pixels), its heading and its text: the words are the heading, so one line is shown.
    let tip = StructureBuilder::new()
        .add_field("")
        .append_field(none())
        .add_field(tooltip)
        .add_field("")
        .build();
    let mut p = HashMap::from([
        ("Category", Value::from("ApplicationStatus")),
        ("Id", "doze".into()),
        ("Title", "doze".into()),
        ("Status", "Active".into()),
        ("WindowId", 0i32.into()),
        ("IconName", "".into()),
        (
            "IconPixmap",
            Value::Array(picture::array(s.pictures.of(icon))),
        ),
        ("OverlayIconName", "".into()),
        ("OverlayIconPixmap", none()),
        ("AttentionIconName", "".into()),
        ("AttentionIconPixmap", none()),
        ("AttentionMovieName", "".into()),
        // A click on the item opens the window; the menu is the other button's.
        ("ItemIsMenu", false.into()),
        (
            "Menu",
            ObjectPath::from_static_str_unchecked(MENU_PATH).into(),
        ),
    ]);
    if let Ok(tip) = tip {
        p.insert("ToolTip", tip.into());
    }
    p
}

/// The menu's own properties.
pub(super) fn menu_props() -> menu::Props {
    HashMap::from([
        ("Version", Value::from(3u32)),
        ("TextDirection", "ltr".into()),
        ("Status", "normal".into()),
        ("IconThemePath", Vec::<String>::new().into()),
    ])
}

/// What both objects say of themselves to a desktop (or a person with a bus browser) that asks.
pub(super) const ITEM_XML: &str = r#"<node><interface name="org.kde.StatusNotifierItem">
<property name="Category" type="s" access="read"/><property name="Id" type="s" access="read"/>
<property name="Title" type="s" access="read"/><property name="Status" type="s" access="read"/>
<property name="WindowId" type="i" access="read"/><property name="IconName" type="s" access="read"/>
<property name="IconPixmap" type="a(iiay)" access="read"/><property name="OverlayIconName" type="s" access="read"/>
<property name="OverlayIconPixmap" type="a(iiay)" access="read"/><property name="AttentionIconName" type="s" access="read"/>
<property name="AttentionIconPixmap" type="a(iiay)" access="read"/><property name="AttentionMovieName" type="s" access="read"/>
<property name="ToolTip" type="(sa(iiay)ss)" access="read"/><property name="ItemIsMenu" type="b" access="read"/>
<property name="Menu" type="o" access="read"/>
<method name="Activate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="SecondaryActivate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="ContextMenu"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="Scroll"><arg name="delta" type="i" direction="in"/><arg name="orientation" type="s" direction="in"/></method>
<signal name="NewTitle"/><signal name="NewIcon"/><signal name="NewAttentionIcon"/><signal name="NewOverlayIcon"/>
<signal name="NewToolTip"/><signal name="NewStatus"><arg name="status" type="s"/></signal>
</interface><node name="Menu"/></node>"#;

pub(super) const MENU_XML: &str = r#"<node><interface name="com.canonical.dbusmenu">
<property name="Version" type="u" access="read"/><property name="TextDirection" type="s" access="read"/>
<property name="Status" type="s" access="read"/><property name="IconThemePath" type="as" access="read"/>
<method name="GetLayout"><arg name="parentId" type="i" direction="in"/><arg name="recursionDepth" type="i" direction="in"/>
<arg name="propertyNames" type="as" direction="in"/><arg name="revision" type="u" direction="out"/>
<arg name="layout" type="(ia{sv}av)" direction="out"/></method>
<method name="GetGroupProperties"><arg name="ids" type="ai" direction="in"/><arg name="propertyNames" type="as" direction="in"/>
<arg name="properties" type="a(ia{sv})" direction="out"/></method>
<method name="GetProperty"><arg name="id" type="i" direction="in"/><arg name="name" type="s" direction="in"/>
<arg name="value" type="v" direction="out"/></method>
<method name="Event"><arg name="id" type="i" direction="in"/><arg name="eventId" type="s" direction="in"/>
<arg name="data" type="v" direction="in"/><arg name="timestamp" type="u" direction="in"/></method>
<method name="EventGroup"><arg name="events" type="a(isvu)" direction="in"/><arg name="idErrors" type="ai" direction="out"/></method>
<method name="AboutToShow"><arg name="id" type="i" direction="in"/><arg name="needUpdate" type="b" direction="out"/></method>
<method name="AboutToShowGroup"><arg name="ids" type="ai" direction="in"/><arg name="updatesNeeded" type="ai" direction="out"/>
<arg name="idErrors" type="ai" direction="out"/></method>
<signal name="ItemsPropertiesUpdated"><arg name="updatedProps" type="a(ia{sv})"/><arg name="removedProps" type="a(ias)"/></signal>
<signal name="LayoutUpdated"><arg name="revision" type="u"/><arg name="parent" type="i"/></signal>
</interface></node>"#;
