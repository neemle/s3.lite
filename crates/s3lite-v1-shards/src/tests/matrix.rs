use crate::geometry::Geometry;
use crate::matrix::Matrix;
use s3lite_stored_model::{ShardError, ShardGeometry};

fn two_and_two() -> Matrix {
    let geometry = ShardGeometry {
        data_shards: 2,
        parity_shards: 2,
        block_size: 16,
    };
    Matrix::new(&Geometry::new(geometry).expect("valid geometry"))
}

#[test]
fn shards_of_different_lengths_are_not_coded() {
    let refused = Err(ShardError::Invalid("shards the matrix cannot take"));
    assert_eq!(two_and_two().parity(&[vec![1, 2], vec![3]]), refused);
}

#[test]
fn fewer_shards_than_the_data_count_are_not_joined() {
    let refused = Err(ShardError::Invalid("too few shards for the matrix"));
    assert_eq!(two_and_two().join(vec![Some(vec![1]), None, None, None]), refused);
}
