
// ---- minimal element tree used to emulate encoding/xml's Decode into the structs above ----
pub(super) struct XElem {
    pub(super) name: String,
    pub(super) text: String,
    pub(super) children: Vec<XElem>,
}

impl XElem {
pub(super) fn leaf(name: String) -> XElem {
        XElem {
            name,
            text: String::new(),
            children: Vec::new(),
        }
    }
}
