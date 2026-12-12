//! The Parameters row menu's Move up / Move down actions reorder user parameters (#1187).
use serde_json::json;
use solidcraft_ui_egui::scenario::Harness;

fn order(h: &mut Harness) -> Vec<String> {
    let v = h.app.session.execute("parameters.list", &json!({"filter": "user"})).unwrap();
    v["parameters"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap().to_string()).collect()
}

fn move_parameter(h: &mut Harness, name: &str, side: &str) {
    h.step(&json!({"click":{"handle":format!("param:menu:{name}")}})).unwrap();
    h.step(&json!({"click":{"handle":format!("param:{side}:{name}")}})).unwrap();
    // Disabled endpoint actions leave the menu open; close it before the next row's gesture.
    h.step(&json!({"click":{"handle":"dialog:Filter"}})).unwrap();
    h.frames(2);
}

#[test]
fn arrows_move_user_parameters_up_and_down() {
    let mut h = Harness::new();
    for (n, e) in [("a", "1 mm"), ("b", "2 mm"), ("c", "3 mm")] {
        h.app.session.execute("parameters.add", &json!({"name": n, "expression": e})).unwrap();
    }
    // The Browser's Parameters row starts this command; the ribbon shows only the active tab.
    h.call("ui.start", json!({"command":"parameters.change"}));
    h.frames(3);
    assert!(h.app.params.is_some());
    h.frames(3);
    move_parameter(&mut h, "a", "after");
    assert_eq!(order(&mut h), ["b", "a", "c"]);
    move_parameter(&mut h, "c", "before");
    assert_eq!(order(&mut h), ["b", "c", "a"]);
    // The first row cannot move up, the last cannot move down.
    move_parameter(&mut h, "b", "before");
    move_parameter(&mut h, "a", "after");
    assert_eq!(order(&mut h), ["b", "c", "a"]);
    assert!(h.app.params.as_ref().unwrap().error.is_none());
    h.app.run("edit.undo", json!({})).unwrap();
    assert_eq!(order(&mut h), ["b", "a", "c"]);
    h.app.run("edit.redo", json!({})).unwrap();
    assert_eq!(order(&mut h), ["b", "c", "a"]);
}

#[test]
fn grouped_parameters_keep_favorites_and_collapse_through_a_rename() {
    use solidcraft_ui_egui::scenario::{count_of, handle_at};

    let mut h = Harness::new();
    for (name, expression, unit, favorite) in [("span", "20 mm", "mm", false), ("tag", "Servo", "text", true)] {
        h.app.run("parameters.add", json!({"name": name, "expression": expression, "unit": unit, "favorite": favorite})).unwrap();
    }
    let group = h.app.run("parameters.group.create", json!({"name": "Mount"})).unwrap()["group"]["id"].as_u64().unwrap();
    let empty = h.app.run("parameters.group.create", json!({"name": "Empty"})).unwrap()["group"]["id"].as_u64().unwrap();
    for name in ["span", "tag"] {
        h.app.run("parameters.group.assign", json!({"name": name, "group": group})).unwrap();
    }

    h.call("ui.start", json!({"command": "parameters.change"}));
    h.frames(6);
    let band = format!("params:user-group:{group}");
    let members = format!("dialog:table:parameters:group:user-group:{group}:count");
    let empty_members = format!("dialog:table:parameters:group:user-group:{empty}:count");
    assert_eq!(count_of("params:favorites:count"), Some(1.0));
    assert_eq!(count_of(&members), Some(2.0));
    assert!(handle_at("param:tag").is_some());
    assert!(handle_at(&format!("dialog:table:user-group:{empty}:add")).is_some());
    assert_eq!(count_of(&empty_members), Some(0.0));
    assert!(handle_at("param:span").is_some());

    h.step(&json!({"click": {"handle": band}})).unwrap();
    h.frames(3);
    assert!(handle_at("param:span").is_none());
    h.app.run("parameters.group.rename", json!({"group": group, "name": "Board"})).unwrap();
    h.frames(3);
    assert!(handle_at("param:span").is_none());
    h.step(&json!({"click": {"handle": band}})).unwrap();
    h.frames(3);
    assert!(handle_at("param:span").is_some());

    h.app.params.as_mut().unwrap().filter = "span".into();
    h.frames(3);
    assert_eq!(count_of(&members), Some(1.0));
    assert!(handle_at(&format!("params:user-group:{empty}")).is_none());
    h.app.params.as_mut().unwrap().filter.clear();
    h.frames(3);
    h.step(&json!({"click":{"handle":"params:view:favorites"}})).unwrap();
    h.frames(3);
    assert!(handle_at("param:favorite:tag").is_some());
    assert!(handle_at("param:span").is_none());
    h.step(&json!({"click":{"handle":"param:star:tag"}})).unwrap();
    h.frames(3);
    assert_eq!(count_of("params:favorites:count"), Some(0.0));
    h.step(&json!({"click":{"handle":"params:view:groups"}})).unwrap();
    h.frames(3);
    assert_eq!(h.app.session.doc.user_parameter_groups.membership("tag"), Some(group));
    assert_eq!(count_of(&members), Some(2.0));
}

#[test]
fn both_parameter_views_edit_the_same_group_member() {
    use solidcraft_ui_egui::scenario::{handle_at, rect_of};
    let mut h = Harness::new();
    let group = h.app.run("parameters.group.create", json!({"name":"Mount"})).unwrap()["group"]["id"].as_u64().unwrap();
    h.app.run("parameters.add", json!({"name":"span","expression":"20 mm","favorite":true})).unwrap();
    h.app.run("parameters.group.assign", json!({"name":"span","group":group})).unwrap();
    h.call("ui.start", json!({"command":"parameters.change"}));
    h.frames(6);
    assert!(handle_at("params:key:toggle").is_none());
    for (tab, value) in [("groups", "23 mm"), ("favorites", "30 mm")] {
        h.run(&json!([
            {"click":{"handle":format!("params:view:{tab}")}},
            {"click":{"handle":"param:span"}}, {"key":"A","cmd":true}, {"text":value}, {"key":"Enter"}
        ]))
        .unwrap();
        h.frames(4);
        assert_eq!(h.app.session.doc.param("span").unwrap().expr, value);
        assert_eq!(h.app.session.doc.user_parameter_groups.membership("span"), Some(group));
    }
    h.step(&json!({"click":{"handle":"params:key:toggle"}})).unwrap();
    h.frames(4);
    assert!(rect_of("params:key:slider:span").is_some());
    assert_eq!(order(&mut h), ["span"]);
}

#[test]
fn narrow_parameter_tabs_and_empty_group_controls_fit_the_card() {
    use solidcraft_ui_egui::scenario::rect_of;
    for width in [420.0_f32, 520.0, 850.0] {
        let mut h = Harness::new();
        h.call("ui.resize", json!({"width":1280,"height":900}));
        h.ctx.data_mut(|d| d.insert_persisted(egui::Id::unique("sc_params_width"), width));
        let group = h.app.run("parameters.group.create", json!({"name":"Mounting plate and hole spacing"})).unwrap()["group"]["id"].as_u64().unwrap();
        h.call("ui.start", json!({"command":"parameters.change"}));
        h.frames(8);
        let body = rect_of("dialog:body:viewport").unwrap();
        let mut previous = egui::Rect::NOTHING;
        for key in [
            "params:view:favorites",
            "params:view:groups",
            "params:view:dimensions",
            "params:header:actions",
            "params:import",
            "params:export_csv",
            "params:export_json",
            "dialog:Filter",
            "dialog:table:parameters:group:user",
            "dialog:table:user:add",
            &format!("dialog:table:parameters:group:user-group:{group}"),
            &format!("dialog:table:user-group:{group}:add"),
        ] {
            let rect = rect_of(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!(body.expand(1.0).contains_rect(rect), "{width} {key}: {rect:?} clipped by {body:?}");
            assert!(rect.left() >= previous.right() || rect.top() >= previous.bottom(), "{width} {key}: {rect:?} overlaps {previous:?}");
            previous = rect;
        }
    }
}

#[test]
fn nested_parameter_moves_follow_the_same_favorite_at_both_widths() {
    use solidcraft_ui_egui::scenario::{count_of, handle_at, rect_of};
    for width in [420.0_f32, 980.0] {
        let mut h = Harness::new();
        h.call("ui.resize", json!({"width":1440,"height":1100}));
        h.ctx.data_mut(|d| d.insert_persisted(egui::Id::unique("sc_params_width"), width));
        let root = h.app.run("parameters.group.create", json!({"name":"servo","namespace":true})).unwrap()["group"]["id"].clone();
        let child = h.app.run("parameters.group.create", json!({"name":"mounting","parent":root})).unwrap()["group"]["id"].as_u64().unwrap();
        let key = "servo.mounting.hole";
        h.app.run("parameters.add", json!({"name":key,"expression":"3 mm","favorite":true})).unwrap();
        h.call("ui.start", json!({"command":"parameters.change"}));
        h.frames(6);

        let body = rect_of("dialog:body:viewport").unwrap();
        let band = format!("dialog:table:parameters:group:user-group:{child}");
        assert_eq!(count_of(&format!("{band}:count")), Some(1.0));
        let header = rect_of(&band).unwrap();
        let cell = rect_of(&format!("param:{key}")).unwrap();
        let add = rect_of(&format!("dialog:table:user-group:{child}:add")).unwrap();
        for rect in [header, cell, add] {
            assert!(body.expand(1.0).contains_rect(rect), "{width} {rect:?} clipped by {body:?}");
        }
        assert!(header.bottom() <= cell.top() && cell.bottom() <= add.top());

        h.step(&json!({"click":{"handle":"params:view:favorites"}})).unwrap();
        h.frames(4);
        assert!(handle_at(&format!("param:favorite:{key}")).is_some());
        h.app.run("parameters.group.rename", json!({"group":child,"name":"drill","parent":null})).unwrap();
        h.frames(4);
        assert!(handle_at(&format!("param:favorite:{key}")).is_none());
        assert!(handle_at("param:favorite:drill.hole").is_some());
        h.run(&json!([
            {"click":{"handle":"param:drill.hole"}}, {"key":"A","cmd":true}, {"text":"4 mm"}, {"key":"Enter"}
        ]))
        .unwrap();
        h.frames(4);
        h.step(&json!({"click":{"handle":"params:view:groups"}})).unwrap();
        h.frames(4);
        assert!(handle_at("param:drill.hole").is_some());
        assert_eq!(h.app.session.doc.param("drill.hole").unwrap().expr, "4 mm");
        assert_eq!(h.app.session.doc.user_parameter_groups.membership("drill.hole"), Some(child));
        assert_eq!(count_of(&format!("{band}:count")), Some(1.0));
    }
}
