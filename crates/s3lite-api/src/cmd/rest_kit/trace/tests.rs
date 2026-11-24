use super::*;

// The default port of a node is not part of its name in a trace; any other port is, and so are the colons of a bare IPv6 address.
#[test]
fn the_default_port_of_a_node_is_left_out_of_its_name() {
    for (name, shown) in [
        ("node1:443", "node1"),
        ("node1:80", "node1"),
        ("node1:9000", "node1:9000"),
        ("10.0.0.1:443", "10.0.0.1"),
        ("[::1]:443", "::1"),
        ("[::1]:9000", "[::1]:9000"),
        ("::1:443", "::1:443"),
        ("[::1:443", "[::1:443"),
        ("::1]:80", "::1]:80"),
        ("node1", "node1"),
    ] {
        assert_eq!(without_default_port(name.to_string()), shown, "{name}");
    }
}
