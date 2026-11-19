"""Unit tests of scripts/msgp_gen.py:  python -m unittest discover -s scripts/tests

The regeneration check is the one that matters in CI: every `*_gen.rs` listed in scripts/msgp_model.json must be exactly
what the generator emits (plus its hand written tail), so a hand edit of generated code or a model change without
regeneration fails here. The other tests pin the shape of the emitted code: inside the rulebook limits and without
silenced lints.
"""
import os
import re
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import msgp_gen as G  # noqa: E402

ALLOWED_SHORT = {"i", "j", "x", "y", "z", "w", "n", "k", "f", "T", "E", "F", "K", "V", "R", "_"}


def field(wire, go_type, rust_type, rust=None, omitempty=False, allownil=False):
    return {"wire": wire, "go_name": wire, "go_type": go_type, "rust": rust or wire.lower(), "rust_type": rust_type,
            "omitempty": omitempty, "allownil": allownil}


def entry_of(*specs, go_types=None, rust_types=None):
    return {"sources": ["go-src/x_gen.go"], "uses": ["use super::*;"], "manual": [], "types": list(specs),
            "go_types": go_types or {}, "rust_types": rust_types or {}}


def struct_spec(name, fields, **extra):
    spec = {"kind": "struct", "go": name, "rust": name, "fields": fields}
    spec.update(extra)
    return spec


def function_bodies(text):
    """(signature, number of code lines in the body) of every function of the text (4 space indented methods and free functions)."""
    out, lines, index = [], text.split("\n"), 0
    while index < len(lines):
        match = re.match(r"^( *)(?:pub )?fn .*\{$", lines[index])
        if match:
            closing = match.group(1) + "}"
            end = index + 1
            while lines[end] != closing:
                end += 1
            body = [line for line in lines[index + 1:end] if line.strip() and not line.strip().startswith("//")]
            out.append((lines[index].strip(), len(body)))
            index = end
        index += 1
    return out


class RegenerationTest(unittest.TestCase):
    def test_every_generated_file_matches_the_model(self):
        self.assertEqual(G.check_or_write(write=False), [], "run: python scripts/msgp_gen.py --write")

    def test_generated_code_is_inside_the_limits_and_silences_nothing(self):
        for path, entry in sorted(G.load_model().items()):
            text = G.render_file(entry, "")
            self.assertNotRegex(text, r"#!?\[(allow|expect)", path)
            for signature, size in function_bodies(text):
                self.assertLessEqual(size, 30, "%s: %s" % (path, signature))

    def test_generated_code_has_no_short_identifiers(self):
        pattern = re.compile(r"(?:\blet (?:mut )?([A-Za-z_]\w*)\b|\|([^|]*)\||[(,] *(?:mut )?([A-Za-z_]\w*): )")
        for path, entry in sorted(G.load_model().items()):
            text = G.render_file(entry, "")
            for match in pattern.finditer(text):
                names = [match.group(1)] + [part.strip().split(":")[0].replace("mut ", "") for part in (match.group(2) or "").split(",")] + [match.group(3)]
                for name in names:
                    if name and len(name) < 2:
                        self.assertIn(name, ALLOWED_SHORT, "%s: %s" % (path, match.group(0)))


class EmitterTest(unittest.TestCase):
    def render(self, *specs, **named):
        return G.render_file(entry_of(*specs, **named), "")

    def test_map_codec_is_a_table_of_field_decoders(self):
        text = self.render(struct_spec("Sample", [field("Name", "string", "String"), field("Size", "int64", "i64")]))
        self.assertIn("msgp::append_map_header(bytes, 2)", text)
        self.assertIn('msgp::FieldDecoder { name: "Name", bit: 0, decode: Sample::decode_field_name }', text)
        self.assertIn("msgp::read_map_fields(self, bytes, SAMPLE_FIELDS)", text)
        self.assertIn("msgp::append_int64(output, self.size as i64)", text)

    def test_tuple_codec_writes_an_array_without_keys(self):
        text = self.render(struct_spec("Pair", [field("Left", "uint32", "u32"), field("Right", "bool", "bool")], tuple=True))
        self.assertIn("msgp::append_array_header(bytes, 2)", text)
        self.assertIn("msgp::read_tuple_header(bytes, 2)?", text)
        self.assertNotIn('append_string(output, "Left")', text)

    def test_omitempty_fields_shrink_the_map_header_and_are_cleared_when_asked(self):
        spec = struct_spec("Sample", [field("Name", "string", "String"), field("Tags", "[]string", "Vec<String>", omitempty=True)], clearomitted=True)
        text = self.render(spec)
        self.assertIn("msgp::append_map_header(bytes, self.wire_field_count())", text)
        self.assertIn("2 - omitted.iter().filter(|flag| **flag).count() as u32", text)
        self.assertIn("if !self.tags.is_empty() {", text)
        self.assertIn('msgp::FieldDecoder { name: "Tags", bit: 0x1, decode: Sample::decode_field_tags }', text)
        self.assertIn("msgp::clear_unless_seen(seen, 0x1, &mut self.tags);", text)

    def test_allownil_fields_write_nil_when_empty_and_read_nil_as_default(self):
        text = self.render(struct_spec("Sample", [field("Name", "string", "String", allownil=True)]))
        self.assertIn("msgp::append_nil_when_with(output, self.name.is_empty(), |output| msgp::append_string(output, &self.name));", text)
        self.assertIn("msgp::read_default_on_nil_into(bytes, &mut self.name,", text)

    def test_containers_are_built_from_the_msgp_combinators(self):
        text = self.render(struct_spec("Sample", [field("Index", "map[string][]int64", "HashMap<String, Vec<i64>>"),
                                                  field("Parent", "*Sample", "Option<Box<Sample>>")]))
        self.assertIn("msgp::append_map_with(output, self.index.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_array_with(", text)
        self.assertIn("msgp::read_map_into(bytes, &mut self.index,", text)
        self.assertIn("msgp::append_option_of(output, self.parent.as_deref(), |output, value| value.marshal_msg(output))?;", text)
        self.assertIn("msgp::read_boxed_option_into(bytes, &mut self.parent, |bytes, slot| slot.unmarshal_msg(bytes))", text)

    def test_encoders_that_cannot_fail_return_the_bytes_and_are_called_that_way(self):
        G.CANNOT_FAIL_ENCODERS.update({"Inner", "Level"})
        self.addCleanup(G.CANNOT_FAIL_ENCODERS.difference_update, {"Inner", "Level"})
        inner = struct_spec("Inner", [field("Name", "string", "String")])
        outer = struct_spec("Outer", [field("Inner", "Inner", "Inner"), field("Inners", "[]Inner", "Vec<Inner>"), field("Level", "Level", "Level")])
        scalar = {"kind": "scalar", "go": "Level", "rust": "Level", "under": "uint8", "rust_inner": "u8"}
        text = self.render(inner, outer, scalar)
        self.assertIn("pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {", text)
        self.assertIn("pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {\n        Ok(self.encode_msg(bytes))", text)
        self.assertIn("output = self.inner.encode_msg(output);", text)
        self.assertIn("msgp::append_array_with(output, self.inners.iter(), |output, item| item.encode_msg(output));", text)
        self.assertIn("output = self.level.encode_msg(output);", text)
        self.assertNotIn("?;", text.split("fn unmarshal_msg")[0])

    def test_many_fields_are_split_over_helper_functions_inside_the_limits(self):
        fields = [field("Field%d" % number, "string", "String", rust="field_%d" % number) for number in range(40)]
        text = self.render(struct_spec("Wide", fields))
        self.assertIn("fn encode_fields_2(&self, mut output: Vec<u8>)", text)
        self.assertLessEqual(max(size for _, size in function_bodies(text)), 30)

    def test_newtypes_and_aliases_get_their_codecs(self):
        scalar = {"kind": "scalar", "go": "level", "rust": "Level", "under": "uint8", "rust_inner": "u8"}
        alias = {"kind": "alias", "go": "scanStatus", "rust": "ScanStatus", "under": "uint8", "rust_inner": "u8"}
        text = self.render(scalar, alias)
        self.assertIn("impl Level {", text)
        self.assertIn("msgp::append_uint8(output, self.0 as u8)", text)
        self.assertIn("pub fn scan_status_marshal_msg(value: &ScanStatus, bytes: Vec<u8>)", text)
        self.assertIn("msgp::read_value_into(bytes, value, msgp::read_uint8_bytes)", text)

    def test_a_type_the_generator_cannot_express_is_reported_not_emitted(self):
        text = self.render(struct_spec("Locked", [field("Map", "map[string]int", "Lock<HashMap<String, i32>>")]))
        self.assertIn("// MANUAL(msgp_gen): Locked: map with Rust type Lock<HashMap<String, i32>>", text)
        self.assertNotIn("impl Locked", text)

    def test_the_hand_written_tail_survives(self):
        entry = entry_of(struct_spec("Sample", [field("Name", "string", "String")]))
        current = G.render_file(entry, "") + "\n" + G.HAND_MARK_TEXT + "\nfn hand() {}\n"
        again = G.render_to_disk_form(entry, current)
        self.assertEqual(again, current)

    def test_line_endings_of_the_file_are_kept(self):
        entry = entry_of(struct_spec("Sample", [field("Name", "string", "String")]))
        current = G.render_file(entry, "").replace("\n", "\r\n")
        self.assertEqual(G.render_to_disk_form(entry, current), current)


if __name__ == "__main__":
    unittest.main()
