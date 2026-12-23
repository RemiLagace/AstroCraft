//! Relevé photographique DSS2, par le service hips2fits du CDS : proche infrarouge, rouge et bleu,
//! couvrant tout le ciel.

use crate::cards::BLOCK;
use crate::net::query;
use crate::sets::{FileRef, Filter, Set, Target};
use crate::text::round;

const HIPS: &str = "https://alasky.cds.unistra.fr/hips-image-services/hips2fits";

pub fn search(target: &Target) -> Vec<Set> {
    let field = (target.size.unwrap_or(0.5) * 1.6).clamp(0.35, 4.0);
    let width = (field * 3600.0).clamp(1200.0, 2400.0).round_ties_even() as u64; // 1 seconde d'arc par pixel au mieux
    let height = width * 3 / 4;
    let place = [format!("{:.5}", target.ra), format!("{:.5}", target.dec), format!("{field:.4}"), "TAN".into()];
    let link = |survey: &str, w: u64, h: u64, form: &str| {
        format!("{HIPS}?{}", query(&[("hips", &format!("CDS/P/DSS2/{survey}")), ("width", &w.to_string()), ("height", &h.to_string()),
                                     ("format", form), ("ra", &place[0]), ("dec", &place[1]), ("fov", &place[2]), ("projection", &place[3])]))
    };
    let filters = [("NIR", "R", 810), ("red", "G", 650), ("blue", "B", 460)].map(|(survey, name, wave)| Filter {
        name: name.into(),
        original: format!("DSS2 {survey}"),
        wavelength: Some(wave),
        exposure: 0.0,
        bytes: Some(width * height * 2 + 4 * BLOCK as u64),
        chosen: false,
        files: vec![FileRef { url: link(survey, width, height, "fits"), name: survey.into(), ..FileRef::default() }],
    });
    vec![Set {
        source: "sky",
        kind: "finished",
        license: Some("CC BY-NC-SA 4.0"),
        title: target.name.clone(),
        telescope: "Digitized Sky Survey 2".into(),
        instrument: "Palomar / UK Schmidt".into(),
        field: Some(round(field, 2)),
        filters: filters.into(),
        credit: "Digitized Sky Survey (STScI/NASA, AURA, Caltech, UKSTU/AAO), provided by CDS hips2fits. CC BY-NC-SA 4.0".into(),
        previews: vec![link("color", 480, 360, "jpg")],
        ..Set::default()
    }.finish(&place.join("|"))]
}
