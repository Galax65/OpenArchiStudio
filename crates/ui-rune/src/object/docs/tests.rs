//! The open documents with no window: which is shown, what finds one to bring forward, the names a new family takes.

use openarchistudio_core::engine::Session;
use openarchistudio_core::object::Category;

use super::*;

fn open(families: &mut ObjectDocuments, project: &Model, name: &str) -> DocId {
    families.open(|id| ObjectDoc::blank(id, project, Category::Furniture, name)).expect("a document")
}

#[test]
fn a_document_opened_is_shown_and_the_ids_never_repeat() {
    let project = Session::new();
    let mut families = ObjectDocuments::default();
    assert!(families.is_empty() && families.active_doc().is_none());
    let a = open(&mut families, &project.model, "Table");
    let b = open(&mut families, &project.model, "Chair");
    assert_ne!(a, b);
    assert_eq!(families.active, Some(b));
    assert_eq!(families.active_doc().map(ObjectDoc::name).as_deref(), Some("Chair"));
    assert!(families.activate(a) && families.active == Some(a));
    families.show_project();
    assert!(families.active.is_none() && families.active_doc().is_none());
    assert!(!families.activate(DocId(99)), "a document that is not open is not shown");
    assert_eq!(families.names().len(), 2);
}

#[test]
fn closing_the_shown_one_brings_the_last_forward_and_the_last_one_brings_the_project() {
    let project = Session::new();
    let mut families = ObjectDocuments::default();
    let a = open(&mut families, &project.model, "Table");
    let b = open(&mut families, &project.model, "Chair");
    families.closing = Some(b);
    families.remove(b);
    assert_eq!((families.active, families.closing), (Some(a), None));
    families.remove(a);
    assert!(families.active.is_none() && families.is_empty());
    // An id is not used twice even after its document is gone.
    let c = open(&mut families, &project.model, "Stool");
    assert!(c != a && c != b);
}

#[test]
fn a_document_is_found_by_the_family_or_the_file_it_came_from() {
    let project = Session::new();
    let mut families = ObjectDocuments::default();
    let a = families.open(|id| ObjectDoc::blank(id, &project.model, Category::Furniture, "Table")).expect("a document");
    assert_eq!(families.of_family("Table"), None, "a new family is of no project family");
    let b = families
        .open(|id| {
            let mut doc = ObjectDoc::blank(id, &project.model, Category::Furniture, "Chair")?;
            doc.original = Some("Chair".into());
            doc.path = Some(std::path::PathBuf::from("/tmp/Chair.bimf"));
            Ok(doc)
        })
        .expect("a document");
    assert_eq!(families.of_family("Chair"), Some(b));
    assert_eq!(families.of_file(std::path::Path::new("/tmp/Chair.bimf")), Some(b));
    assert_eq!(families.of_file(std::path::Path::new("/tmp/Other.bimf")), None);
    assert_ne!(a, b);
}

#[test]
fn a_new_family_is_named_after_the_first_free_number() {
    let mut project = Session::new();
    let mut families = ObjectDocuments::default();
    assert_eq!(families.next_name(&project.model), "Object 1");
    open(&mut families, &project.model, "Object 1");
    assert_eq!(families.next_name(&project.model), "Object 2", "an open document's name is taken");
    let taken = ObjectDoc::blank(DocId(9), &project.model, Category::Furniture, "Object 2").expect("a document");
    project.execute("object", &taken.load_params(None).expect("params")).expect("loaded");
    assert_eq!(families.next_name(&project.model), "Object 3", "and so is a name the project has");
}
