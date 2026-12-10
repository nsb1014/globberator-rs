//! Public attach operation: defaults, host choice, reflection, and recipe overrides.
use gb_core::Recipe;
use gb_tools::ops::{attach_item, new_recipe, Where};
use serde_json::json;

#[test]
fn surface_defaults_and_instance_seat() {
    let base = new_recipe("fixture", "blank").unwrap();
    let shape = json!({"uid":"plate", "part":"limb_girdle_skin_fold"});
    let (nominal, _) = attach_item(&base, &shape, &Where::default()).unwrap();
    let place = |v| gb_rig::layout(&Recipe(v)).unwrap();
    let default = place(nominal.clone());
    let mut explicit = nominal.clone();
    explicit["parts"][0]["mount"] = json!({"bind":["r0","r1",0.7],"theta":0,"depth":1});
    let expected = place(explicit);
    let l = &default.parts.iter().find(|p| p.uid == "plate_L").unwrap().origin;
    assert_eq!(l, &expected.parts.iter().find(|p| p.uid == "plate_L").unwrap().origin);
    assert!(default.parts.iter().any(|p| p.uid == "plate_R"));
    let mut shallow = nominal;
    shallow["parts"][0]["inset"] = json!(0.0);
    let shallow = place(shallow);
    assert!(shallow.parts.iter().find(|p| p.uid == "plate_L").unwrap().origin[0] > l[0]);
    assert_eq!(shallow.fits[0]["insetFrom"], "instance");
    assert_eq!(default.fits[0]["insetFrom"], "family");
}

#[test]
fn limb_surface_is_a_child_not_a_replacement_tip() {
    let base = new_recipe("fixture", "quadruped").unwrap();
    let target = Where { on_limb: Some("fore".into()), ..Default::default() };
    let shape = json!({"uid":"knee", "part":"kneecap"});
    let (with_knee, _) = attach_item(&base, &shape, &target).unwrap();
    assert_eq!(with_knee["limbs"][0]["tip"], base["limbs"][0]["tip"]);
    let l = gb_rig::layout(&Recipe(with_knee.clone())).unwrap();
    for side in ["L","R"] {
        let name = format!("knee_{side}");
        let p = l.bones.iter().find(|b| b.name == name).unwrap().parent.as_ref().unwrap();
        assert!(p.starts_with("fore_") && p.ends_with(side), "{p}");
    }
    let tip = json!({"part":"foot_hoof", "fit":{"length":0.2}, "rot":[0,15,0]});
    let (with_tip, _) = attach_item(&with_knee, &tip, &target).unwrap();
    assert_eq!(with_tip["limbs"][0]["tip"], tip);
    assert!(attach_item(&base, &shape, &Where::default()).is_err());
}

#[test]
fn discovery_reports_native_slot_support() {
    let catalog = gb_tools::ops::search_parts("", None, None, 400).unwrap();
    let rows = catalog["results"].as_array().unwrap();
    assert_eq!(rows.len(), 328);
    assert_eq!(rows.iter().filter(|r| r["generator"] == "implemented").count(), 309);
    for (id, status) in [("kneecap","implemented"), ("foot_hoof","implemented"),
                         ("arm_grasping","pending"), ("urchin_test","pending")] {
        assert_eq!(gb_tools::ops::describe_part(id).unwrap()["generator"], status);
    }
}

#[test]
fn attach_keeps_opt_in_contact_mode() {
    let base = new_recipe("fixture", "quadruped").unwrap();
    let target = Where { on_limb: Some("fore".into()), ..Default::default() };
    for mode in ["anatomical", "tipMesh"] {
        let tip = json!({"part":"foot_hoof", "contactMode":mode, "fit":{"length":0.2}});
        let (next, _) = attach_item(&base, &tip, &target).unwrap();
        let fore = next["limbs"].as_array().unwrap().iter().find(|l| l["uid"] == "fore").unwrap();
        assert_eq!(fore["tip"], tip);
    }
}
