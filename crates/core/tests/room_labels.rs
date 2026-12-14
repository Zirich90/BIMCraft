use bimcraft_core::{engine::Session, model::Model, render};
use serde_json::json;

#[test]
fn room_label_changes_affect_only_the_requested_view_and_round_trip() {
    let mut session = Session::new();
    session
        .script(
            r#"wall {"points":[[0,0],[6000,0],[6000,4000],[0,4000]],"closed":true}
room {"point":[3000,2000],"name":"Помещение для приготовления растворов и хранения уборочного инвентаря","number":"48"}"#,
        )
        .unwrap();
    let images = |m: &Model| {
        let v = render::plan_fit(m, 100000, 640, 480, false);
        (render::png(&render::draw(m, 100000, v)).unwrap(), render::png(&render::draw_at(m, 100000, v, 1.)).unwrap())
    };
    let (plan, sheet) = images(&session.model);
    session.execute("low_voltage_graphics", &json!({"room_labels":{"plan":"number"}})).unwrap();
    let (numbers, same_sheet) = images(&session.model);
    assert!(plan != numbers && sheet == same_sheet);
    session.execute("low_voltage_graphics", &json!({"room_labels":{"sheet":"number_area","model_3d":"number_name"}})).unwrap();
    let (saved, _) = Model::read(&session.model.to_json().unwrap()).unwrap();
    let (same_plan, area_sheet) = images(&saved);
    assert!(numbers == same_plan && sheet != area_sheet);
    let room = saved
        .elements
        .values()
        .find_map(|e| match e {
            bimcraft_core::model::Element::Room(room) => Some(room),
            _ => None,
        })
        .unwrap();
    let caption = render::Drawing::room_caption_3d(&saved, room, "");
    let points: Vec<_> = caption.prims.iter().flat_map(|p| p.points()).collect();
    assert!(points.iter().any(|(_, y)| *y < -30.), "the name occupies several lines");
    assert!(points.iter().all(|(x, _)| x.abs() < 84.), "the name fits the caption width");
    assert_eq!(saved.low_voltage_graphics.room_labels, session.model.low_voltage_graphics.room_labels);
    assert!(session.execute("low_voltage_graphics", &json!({"room_labels":{"sheet":"invalid"}})).is_err());
}

#[test]
fn room_captions_use_the_contour_center_even_when_the_room_point_is_off_center() {
    use bimcraft_core::geom::{P2, Region};
    let rectangle = vec![P2(0., 0.), P2(10., 0.), P2(10., 8.), P2(0., 8.)];
    let seed = P2(1., 1.);
    let rect = Region { outer: rectangle.clone(), holes: vec![] };
    assert_eq!(rect.caption_center(seed), P2(5., 4.));
    let courtyard = Region { outer: rectangle, holes: vec![vec![P2(3., 2.), P2(7., 2.), P2(7., 6.), P2(3., 6.)]] };
    let concave = Region { outer: vec![P2(0., 0.), P2(12., 0.), P2(12., 2.), P2(2., 2.), P2(2., 12.), P2(0., 12.)], holes: vec![] };
    for region in [courtyard, concave] {
        let center = region.caption_center(seed);
        assert!(region.contains(center));
        assert!(region.edge_distance(center) >= region.edge_distance(seed));
    }
}
