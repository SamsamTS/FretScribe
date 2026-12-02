use super::*;
use fretscribe_ui::tabs::TabList;

fn project(p: &str) -> Kind {
    Kind::Project(p.into())
}

fn ids(kinds: &[Kind]) -> (Vec<(TabId, Kind)>, TabId) {
    let mut list = TabList::new(kinds[0].clone());
    for k in &kinds[1..] {
        list.add(k.clone());
    }
    let first = list.iter().next().map(|t| t.0).unwrap();
    (list.iter().map(|(id, k)| (id, k.clone())).collect(), first)
}

#[test]
fn an_open_file_is_selected_where_it_is() {
    let (tabs, _) = ids(&[Kind::Home, project("/x/a.fretscribe"), project("/x/b.fretscribe")]);
    assert_eq!(plan_open(&tabs, tabs[0].0, Path::new("/x/b.fretscribe")), Open::Existing(tabs[2].0));
}

#[test]
fn a_new_file_takes_the_active_home_tab_then_any_home_tab_else_a_new_one() {
    let (tabs, _) = ids(&[Kind::Home, project("/x/a.fretscribe"), Kind::Home]);
    let path = Path::new("/x/c.fretscribe");
    assert_eq!(plan_open(&tabs, tabs[2].0, path), Open::Reuse(tabs[2].0));
    assert_eq!(plan_open(&tabs, tabs[1].0, path), Open::Reuse(tabs[0].0));
    let (tabs, _) = ids(&[Kind::Other, project("/x/a.fretscribe")]);
    assert_eq!(plan_open(&tabs, tabs[0].0, path), Open::New);
}

#[test]
fn holder_ignores_the_tab_asking() {
    let (tabs, _) = ids(&[project("/x/a.fretscribe"), project("/x/b.fretscribe")]);
    assert_eq!(holder(&tabs, Path::new("/x/a.fretscribe"), Some(tabs[0].0)), None);
    assert_eq!(holder(&tabs, Path::new("/x/b.fretscribe"), Some(tabs[0].0)), Some(tabs[1].0));
}
