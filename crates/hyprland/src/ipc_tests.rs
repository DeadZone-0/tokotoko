use serde_json::{json, Value};

use super::*;

const MONITORS: &str = include_str!("../tests/fixtures/monitors.json");
const CLIENTS: &str = include_str!("../tests/fixtures/clients.json");

#[test]
fn captured_world() {
    let monitors: Vec<Monitor> = serde_json::from_str(MONITORS).expect("captured monitors");
    let clients: Vec<Client> = serde_json::from_str(CLIENTS).expect("captured clients");
    let snapshot = world(&monitors, &clients, &[]);
    assert_eq!(snapshot.outputs.len(), 1);
    assert_eq!(snapshot.monitor_info(0).expect("monitor").name, "DVI-D-1");
    assert_eq!(
        snapshot.outputs[0].work,
        Rect::new(0.0, 46.0, 1366.0, 722.0)
    );
    assert_eq!(snapshot.surfaces.len(), 1);
    let surface = &snapshot.surfaces[0];
    assert_eq!(surface.id, 0x18000026);
    assert_eq!(surface.z, 0);
    assert_eq!(surface.rect, Rect::new(10.0, 56.0, 1346.0, 702.0));
    assert!(world(&monitors, &clients, &["steam".into()])
        .surfaces
        .is_empty());
}

#[test]
fn scaled_monitor_work_area() {
    let mut monitors: Value = serde_json::from_str(MONITORS).expect("captured monitors");
    let monitor = &mut monitors[0];
    monitor["x"] = json!(-900);
    monitor["y"] = json!(100);
    monitor["scale"] = json!(1.25);
    monitor["reserved"] = json!([12, 34, 56, 78]);

    for transform in 0..8 {
        monitor["transform"] = json!(transform);
        let monitor: Monitor = serde_json::from_value(monitor.clone()).expect("monitor");
        let output = monitor.output().expect("active output");
        let (w, h) = if transform % 2 == 1 {
            (768.0, 1366.0)
        } else {
            (1366.0, 768.0)
        };
        let (w, h) = (w / 1.25, h / 1.25);
        assert_eq!(output.rect, Rect::new(-900.0, 100.0, w, h));
        assert_eq!(
            output.work,
            Rect::new(-888.0, 134.0, w - 12.0 - 56.0, h - 34.0 - 78.0)
        );
    }
}

#[test]
fn eligible_clients_and_stack_order() {
    let mut monitors: Value = serde_json::from_str(MONITORS).expect("captured monitors");
    let workspace = json!({"address": "name:web", "type": "named", "name": "web"});
    monitors[0]["activeWorkspace"] = workspace.clone();
    let monitors: Vec<Monitor> = serde_json::from_value(monitors).expect("monitors");
    let clients: Value = serde_json::from_str(CLIENTS).expect("captured clients");
    let mut base = clients[0].clone();
    base["workspace"] = workspace;
    let cases = [
        ("01", "floating", json!(false), Some(0)),
        ("02", "floating", json!(true), Some(1)),
        ("03", "focusHistoryID", json!(8), Some(2)),
        ("04", "focusHistoryID", json!(-1), Some(3)),
        ("05", "mapped", json!(false), None),
        ("06", "hidden", json!(true), None),
        ("07", "monitor", json!(7), None),
        ("08", "workspace", json!({"address": "1", "id": 1}), None),
        (
            "09",
            "workspace",
            json!({"address": "name:web", "type": "special"}),
            None,
        ),
        ("0a", "fullscreen", json!(2), None),
        ("0b", "class", json!("ignored"), None),
        ("0c", "pinned", json!(true), Some(5)),
        ("0d", "fullscreen", json!(1), Some(4)),
    ];
    let clients: Vec<Client> = cases
        .iter()
        .map(|(id, key, value, _)| {
            let mut client = base.clone();
            client["stableId"] = json!(id);
            client["floating"] = json!(true);
            client["focusHistoryID"] = json!(0);
            client[*key] = value.clone();
            serde_json::from_value(client).expect("client")
        })
        .collect();

    let snapshot = world(&monitors, &clients, &["ignored".into()]);
    assert!(snapshot.monitor_info(0).expect("monitor").fullscreen);
    for (id, _, _, z) in cases {
        let id = u64::from_str_radix(id, 16).expect("test id");
        assert_eq!(
            snapshot
                .surfaces
                .iter()
                .find(|surface| surface.id == id)
                .map(|surface| surface.z),
            z
        );
    }
}
