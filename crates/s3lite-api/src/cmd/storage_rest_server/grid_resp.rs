use crate::internal::grid;

// Converts the response shape of the async storage handlers into the grid response type.
pub trait GridResp<Resp> {
    fn into_grid_resp(self) -> Resp;
}

impl GridResp<grid::NoPayload> for grid::NoPayload {
    fn into_grid_resp(self) -> grid::NoPayload {
        self
    }
}

impl<R: Default> GridResp<R> for Option<Box<R>> {
    fn into_grid_resp(self) -> R {
        self.map(|boxed| *boxed).unwrap_or_default()
    }
}
