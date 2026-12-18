#![cfg(target_os = "linux")]

use tokotoko_core::geom::Rect;
use tokotoko_kde::World;

#[test]
fn snapshots_keep_logical_coordinates_and_stable_ids() -> anyhow::Result<()> {
    let first = World::from_json(
        include_str!("fixtures/mixed-scale.json"),
        &["ignored".into()],
    )?;
    let next = World::from_json(include_str!("fixtures/next-desktop.json"), &[])?;

    assert_eq!(
        first.outputs[0].rect,
        Rect::new(-1280.0, 0.0, 1280.0, 720.0)
    );
    assert_eq!(
        first.outputs[0].work,
        Rect::new(-1280.0, 30.0, 1280.0, 690.0)
    );
    assert_eq!(first.displays[0].scale, 180);
    assert!(first.displays[1].fullscreen);
    assert!(!next.displays[0].fullscreen);
    assert_eq!(first.outputs[0].id, next.outputs[1].id);
    assert_eq!(next.outputs[0].work, Rect::new(0.0, 10.0, 1920.0, 1070.0));
    assert_ne!(first.desktop, next.desktop);

    assert_eq!(first.surfaces.len(), 2);
    assert_eq!(
        first.surfaces[0].rect,
        Rect::new(-1000.5, 120.25, 640.0, 420.0)
    );
    assert_eq!([first.surfaces[0].z, first.surfaces[1].z], [3, 8]);
    assert_eq!(first.surfaces[1].id, next.surfaces[0].id);
    Ok(())
}
