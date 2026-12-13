use super::support::{BLOCK, all_sound, coder, on_drives, pattern, without};
use s3lite_ports::ports::shards::ShardCoder;
use s3lite_stored_model::{ShardError, ShardSource, ShardState};

/// Every way of losing shards: as many as the parity rebuild, one more does not.
fn survives_losses(coder: &dyn ShardCoder, part: &[u8], parity: u32, data: usize) {
    let stored = part.len() as u64;
    let files = coder.encode_part(part).expect("encodes");
    let length = coder.file_length(Some(stored)).expect("in range").expect("known");
    assert!(files.iter().all(|file| file.len() as u64 == length));
    for lost in 0..1_u32 << files.len() {
        let decoded = coder.decode_part(stored, &without(&files, lost));
        if lost.count_ones() <= parity || part.is_empty() {
            assert_eq!(decoded.expect("enough shards").data, part, "lost {lost:b}");
        } else {
            let sound = files.len() - lost.count_ones() as usize;
            assert_eq!(decoded, Err(ShardError::TooFewShards { sound, needed: data }));
        }
    }
}

#[test]
fn every_block_boundary_survives_the_loss_of_the_parity_count() {
    let block: usize = 64;
    let lengths = [0, 1, 2, 5, 63, 64, 65, 127, 128, 129, 3 * block + 4];
    for (data_shards, parity_shards) in [(1, 0), (1, 1), (2, 0), (2, 2), (3, 2), (5, 3)] {
        let coder = coder(data_shards, parity_shards, block as i64);
        for length in lengths {
            survives_losses(
                coder.as_ref(),
                &pattern(length),
                parity_shards.into(),
                data_shards.into(),
            );
        }
    }
}

#[test]
fn blocks_of_the_current_size_round_trip_at_their_boundaries() {
    let coder = coder(3, 2, BLOCK);
    for length in [BLOCK - 1, BLOCK, BLOCK + 1] {
        let part = pattern(length as usize);
        let files = coder.encode_part(&part).expect("encodes");
        let decoded = coder
            .decode_part(length as u64, &without(&files, 0b00011))
            .expect("rebuilds");
        assert_eq!(decoded.data, part);
    }
}

#[test]
fn blocks_of_the_older_size_round_trip() {
    let block = 10 * BLOCK;
    let coder = coder(2, 2, block);
    let part = pattern(block as usize + 1);
    let files = coder.encode_part(&part).expect("encodes");
    let decoded = coder
        .decode_part(part.len() as u64, &without(&files, 0b0011))
        .expect("rebuilds");
    assert_eq!(decoded.data, part);
}

#[test]
fn a_shard_file_is_the_chunks_of_its_blocks_in_order() {
    let coder = coder(2, 1, 16);
    let part = pattern(37);
    let mut expected = vec![Vec::new(); 3];
    for block in part.chunks(16) {
        for (file, chunk) in expected.iter_mut().zip(coder.encode_block(block).expect("encodes")) {
            file.extend(chunk);
        }
    }
    assert_eq!(coder.encode_part(&part), Ok(expected));
}

#[test]
fn an_empty_block_has_no_chunk() {
    let coder = coder(2, 1, 16);
    assert_eq!(coder.encode_block(&[]), Ok(vec![Vec::new(); 3]));
    let decoded = coder.decode_block(0, &[None, None, None]).expect("nothing to read");
    assert!(decoded.data.is_empty());
    assert_eq!(decoded.states, vec![ShardState::Missing; 3]);
}

#[test]
fn an_empty_part_has_empty_shard_files() {
    let coder = coder(2, 2, BLOCK);
    let files = coder.encode_part(&[]).expect("encodes");
    assert_eq!(files, vec![Vec::<u8>::new(); 4]);
    let decoded = coder.decode_part(0, &on_drives(&files)).expect("nothing to read");
    assert!(decoded.data.is_empty() && all_sound(&decoded.states));
}

#[test]
fn a_block_longer_than_the_block_size_is_refused() {
    let coder = coder(2, 1, 16);
    let refused = ShardError::Invalid("block longer than the block size");
    assert_eq!(coder.encode_block(&[0; 17]), Err(refused));
    assert_eq!(coder.decode_block(17, &[None, None, None]), Err(refused));
}

#[test]
fn one_shard_input_is_needed_per_shard() {
    let coder = coder(2, 1, 16);
    let refused = ShardError::Invalid("one input per shard is needed");
    assert_eq!(coder.decode_block(4, &[None, None]), Err(refused));
    assert_eq!(coder.decode_part(4, &[ShardSource::Absent; 4]), Err(refused));
}
