use crate::language::Language;
use crate::title_starters;

#[test]
fn a_starter_is_made_in_the_projects_language_and_its_grid_fits_its_cells() {
    // The grids' rows each run as wide as the first, and no label is wider than its cell.
    for spec in super::SPECS {
        let across: Vec<f64> = spec.rows.iter().map(|r| r.1.iter().map(|c| c.w).sum::<f64>()).collect();
        assert!(across.iter().all(|w| (w - across[0]).abs() < 1e-9), "{}: the rows differ in width: {across:?}", spec.name);
        let (sx, k) = (spec.width / across[0], spec.k);
        for (_, cells) in spec.rows {
            for cell in *cells {
                let label = crate::titleblock::Text {
                    at: crate::geom::P2(0.0, 0.0),
                    text: cell.label.into(),
                    size: 1.8 * k,
                    angle: 0.0,
                    align: crate::titleblock::Align::Left,
                    color: None,
                    width_factor: 1.0,
                    wrap: None,
                };
                let wide = label.layout("Arial", cell.label).width;
                assert!(wide <= cell.w * sx - 3.0 * k, "{}: `{}` is {wide} mm in a cell {} mm wide", spec.name, cell.label, cell.w * sx);
            }
        }
    }
    let english = title_starters::make("NBR 16752 A4-A3", Language::English).unwrap();
    let portuguese = title_starters::make("nbr 16752 a4-a3 ", Language::Portuguese).unwrap();
    assert_eq!(english.texts.len(), portuguese.texts.len());
    assert!(english.texts.iter().any(|t| t.text == "Project"));
    assert!(portuguese.texts.iter().all(|t| t.text != "Project"), "a Portuguese project has its labels in Portuguese");
}
