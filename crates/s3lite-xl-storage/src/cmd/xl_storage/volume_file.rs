
// A file of a volume: the volume, its directory on the drive and the path of the file on the drive.
pub(crate) struct VolumeFile<'a> {
    pub volume: &'a str,
    pub volume_dir: &'a str,
    pub file_path: &'a str,
}
