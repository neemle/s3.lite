use super::*;

// Every kind of type has children: a basic type none, a list one, a map two, a struct one per field.
#[test]
fn the_children_of_a_type_are_the_types_it_is_made_of() {
    for basic in [Schema::Int, Schema::Uint, Schema::Bytes, Schema::Str] {
        assert!(children(&basic).is_empty());
    }
    assert_eq!(children(&Schema::Slice(Box::new(Schema::Int))).len(), 1);
    assert_eq!(children(&Schema::Map(Box::new(Schema::Str), Box::new(Schema::Bytes))).len(), 2);
    assert_eq!(children(&Schema::Struct("S", vec![("A", "a", Schema::Int), ("B", "b", Schema::Str)])).len(), 2);
}
