//! silo-pkg shim `mimedb` (owner: G5) -- github.com/pgsty/silo-pkg/v3/mimedb
//! Extension -> MIME type database (condensed from mime-db).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use crate::prelude::*;
use once_cell::sync::Lazy;

const DEFAULT_TYPE: &str = "application/octet-stream";

static DB: Lazy<HashMap<&'static str, &'static str>> = Lazy::new(|| {
    let table: &[(&str, &str)] = &[
        // text / web
        ("txt", "text/plain"), ("text", "text/plain"), ("conf", "text/plain"), ("log", "text/plain"),
        ("in", "text/plain"), ("ini", "text/plain"), ("list", "text/plain"), ("def", "text/plain"),
        ("html", "text/html"), ("htm", "text/html"), ("shtml", "text/html"), ("xhtml", "application/xhtml+xml"),
        ("css", "text/css"), ("csv", "text/csv"), ("tsv", "text/tab-separated-values"),
        ("js", "application/javascript"), ("mjs", "application/javascript"), ("json", "application/json"),
        ("map", "application/json"), ("jsonld", "application/ld+json"), ("json5", "application/json5"),
        ("xml", "application/xml"), ("xsl", "application/xml"), ("xsd", "application/xml"), ("dtd", "application/xml-dtd"),
        ("rss", "application/rss+xml"), ("atom", "application/atom+xml"), ("rdf", "application/rdf+xml"),
        ("yaml", "text/yaml"), ("yml", "text/yaml"), ("toml", "application/toml"),
        ("md", "text/markdown"), ("markdown", "text/markdown"), ("rtf", "text/rtf"), ("ics", "text/calendar"),
        ("vcf", "text/vcard"), ("vtt", "text/vtt"), ("srt", "application/x-subrip"), ("sgml", "text/sgml"),
        ("c", "text/x-c"), ("h", "text/x-c"), ("cc", "text/x-c"), ("cpp", "text/x-c"), ("hpp", "text/x-c"),
        ("java", "text/x-java-source"), ("py", "text/x-python"), ("rb", "text/x-ruby"), ("go", "text/x-go"),
        ("rs", "text/x-rust"), ("sh", "application/x-sh"), ("bash", "application/x-sh"), ("csh", "application/x-csh"),
        ("php", "application/x-httpd-php"), ("pl", "text/x-perl"), ("sql", "application/sql"), ("ts", "video/mp2t"),
        ("wasm", "application/wasm"), ("webmanifest", "application/manifest+json"),
        // images
        ("png", "image/png"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("jpe", "image/jpeg"),
        ("gif", "image/gif"), ("bmp", "image/bmp"), ("webp", "image/webp"), ("avif", "image/avif"),
        ("heic", "image/heic"), ("heif", "image/heif"), ("tif", "image/tiff"), ("tiff", "image/tiff"),
        ("svg", "image/svg+xml"), ("svgz", "image/svg+xml"), ("ico", "image/x-icon"), ("cur", "image/x-icon"),
        ("jp2", "image/jp2"), ("psd", "image/vnd.adobe.photoshop"), ("dwg", "image/vnd.dwg"),
        ("djvu", "image/vnd.djvu"), ("jxl", "image/jxl"), ("apng", "image/apng"), ("xbm", "image/x-xbitmap"),
        ("pbm", "image/x-portable-bitmap"), ("pgm", "image/x-portable-graymap"), ("ppm", "image/x-portable-pixmap"),
        ("pnm", "image/x-portable-anymap"), ("tga", "image/x-tga"), ("exr", "image/aces"),
        // audio
        ("mp3", "audio/mpeg"), ("mpga", "audio/mpeg"), ("m4a", "audio/mp4"), ("aac", "audio/aac"),
        ("wav", "audio/wav"), ("weba", "audio/webm"), ("oga", "audio/ogg"), ("ogg", "audio/ogg"),
        ("opus", "audio/ogg"), ("flac", "audio/flac"), ("mid", "audio/midi"), ("midi", "audio/midi"),
        ("aif", "audio/x-aiff"), ("aiff", "audio/x-aiff"), ("wma", "audio/x-ms-wma"), ("ra", "audio/x-realaudio"),
        ("m3u", "audio/x-mpegurl"), ("m3u8", "application/vnd.apple.mpegurl"), ("pls", "audio/x-scpls"),
        ("amr", "audio/amr"), ("au", "audio/basic"), ("snd", "audio/basic"), ("mka", "audio/x-matroska"),
        // video
        ("mp4", "video/mp4"), ("m4v", "video/x-m4v"), ("mpeg", "video/mpeg"), ("mpg", "video/mpeg"),
        ("mpe", "video/mpeg"), ("webm", "video/webm"), ("ogv", "video/ogg"), ("mov", "video/quicktime"),
        ("qt", "video/quicktime"), ("avi", "video/x-msvideo"), ("wmv", "video/x-ms-wmv"), ("flv", "video/x-flv"),
        ("mkv", "video/x-matroska"), ("3gp", "video/3gpp"), ("3g2", "video/3gpp2"), ("asf", "video/x-ms-asf"),
        ("m2ts", "video/mp2t"), ("mts", "video/mp2t"), ("mxf", "application/mxf"), ("swf", "application/x-shockwave-flash"),
        // documents
        ("pdf", "application/pdf"), ("ps", "application/postscript"), ("eps", "application/postscript"),
        ("ai", "application/postscript"), ("epub", "application/epub+zip"), ("mobi", "application/x-mobipocket-ebook"),
        ("doc", "application/msword"), ("dot", "application/msword"),
        ("docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
        ("dotx", "application/vnd.openxmlformats-officedocument.wordprocessingml.template"),
        ("xls", "application/vnd.ms-excel"), ("xlt", "application/vnd.ms-excel"),
        ("xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
        ("xltx", "application/vnd.openxmlformats-officedocument.spreadsheetml.template"),
        ("ppt", "application/vnd.ms-powerpoint"), ("pps", "application/vnd.ms-powerpoint"),
        ("pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation"),
        ("ppsx", "application/vnd.openxmlformats-officedocument.presentationml.slideshow"),
        ("odt", "application/vnd.oasis.opendocument.text"), ("ods", "application/vnd.oasis.opendocument.spreadsheet"),
        ("odp", "application/vnd.oasis.opendocument.presentation"), ("odg", "application/vnd.oasis.opendocument.graphics"),
        ("odf", "application/vnd.oasis.opendocument.formula"), ("mdb", "application/x-msaccess"),
        ("vsd", "application/vnd.visio"), ("pub", "application/x-mspublisher"), ("one", "application/onenote"),
        ("key", "application/vnd.apple.keynote"), ("pages", "application/vnd.apple.pages"), ("numbers", "application/vnd.apple.numbers"),
        ("tex", "application/x-tex"), ("latex", "application/x-latex"), ("dvi", "application/x-dvi"),
        // archives
        ("zip", "application/zip"), ("gz", "application/gzip"), ("gzip", "application/gzip"), ("tgz", "application/gzip"),
        ("tar", "application/x-tar"), ("bz2", "application/x-bzip2"), ("bz", "application/x-bzip"),
        ("xz", "application/x-xz"), ("7z", "application/x-7z-compressed"), ("rar", "application/vnd.rar"),
        ("zst", "application/zstd"), ("lz", "application/x-lzip"), ("lzma", "application/x-lzma"),
        ("z", "application/x-compress"), ("cab", "application/vnd.ms-cab-compressed"), ("jar", "application/java-archive"),
        ("war", "application/java-archive"), ("ear", "application/java-archive"), ("apk", "application/vnd.android.package-archive"),
        ("deb", "application/x-debian-package"), ("rpm", "application/x-rpm"), ("dmg", "application/x-apple-diskimage"),
        ("iso", "application/x-iso9660-image"), ("img", "application/octet-stream"), ("msi", "application/x-msdownload"),
        ("exe", "application/x-msdownload"), ("dll", "application/x-msdownload"), ("bin", "application/octet-stream"),
        ("so", "application/octet-stream"), ("class", "application/java-vm"), ("bat", "application/x-msdownload"),
        ("cpio", "application/x-cpio"), ("shar", "application/x-shar"), ("sit", "application/x-stuffit"),
        ("sea", "application/x-sea"), ("lha", "application/x-lzh-compressed"), ("lzh", "application/x-lzh-compressed"),
        // fonts
        ("woff", "font/woff"), ("woff2", "font/woff2"), ("ttf", "font/ttf"), ("otf", "font/otf"), ("eot", "application/vnd.ms-fontobject"),
        ("ttc", "font/collection"), ("pfb", "application/x-font-type1"), ("pfm", "application/x-font-type1"),
        // data / science
        ("parquet", "application/vnd.apache.parquet"), ("avro", "application/avro"), ("orc", "application/x-orc"),
        ("hdf", "application/x-hdf"), ("h5", "application/x-hdf5"), ("nc", "application/x-netcdf"), ("cdf", "application/x-netcdf"),
        ("mat", "application/x-matlab-data"), ("sav", "application/x-spss-sav"), ("pcap", "application/vnd.tcpdump.pcap"),
        ("db", "application/x-sqlite3"), ("sqlite", "application/x-sqlite3"), ("sqlite3", "application/x-sqlite3"),
        ("ipynb", "application/x-ipynb+json"), ("proto", "text/plain"), ("pb", "application/octet-stream"),
        ("msgpack", "application/msgpack"), ("cbor", "application/cbor"), ("bson", "application/bson"),
        ("stl", "model/stl"), ("obj", "model/obj"), ("gltf", "model/gltf+json"), ("glb", "model/gltf-binary"),
        ("wrl", "model/vrml"), ("vrml", "model/vrml"), ("kml", "application/vnd.google-earth.kml+xml"),
        ("kmz", "application/vnd.google-earth.kmz"), ("gpx", "application/gpx+xml"), ("geojson", "application/geo+json"),
        ("shp", "application/octet-stream"), ("pem", "application/x-pem-file"), ("crt", "application/x-x509-ca-cert"),
        ("cer", "application/pkix-cert"), ("der", "application/x-x509-ca-cert"), ("p12", "application/x-pkcs12"),
        ("pfx", "application/x-pkcs12"), ("p7b", "application/x-pkcs7-certificates"), ("p7c", "application/pkcs7-mime"),
        ("p10", "application/pkcs10"), ("crl", "application/pkix-crl"), ("asc", "application/pgp-signature"),
        ("sig", "application/pgp-signature"), ("gpg", "application/pgp-encrypted"), ("torrent", "application/x-bittorrent"),
        ("ics", "text/calendar"), ("ifb", "text/calendar"), ("eml", "message/rfc822"), ("mime", "message/rfc822"),
        ("msg", "application/vnd.ms-outlook"), ("mbox", "application/mbox"), ("hlp", "application/winhlp"),
        ("chm", "application/vnd.ms-htmlhelp"), ("ttl", "text/turtle"), ("n3", "text/n3"), ("nt", "application/n-triples"),
        ("yang", "application/yang"), ("xslt", "application/xslt+xml"), ("xhtml", "application/xhtml+xml"),
        ("mathml", "application/mathml+xml"), ("mml", "application/mathml+xml"), ("smil", "application/smil+xml"),
        ("wsdl", "application/wsdl+xml"), ("xpi", "application/x-xpinstall"), ("crx", "application/x-chrome-extension"),
        ("ogx", "application/ogg"), ("xspf", "application/xspf+xml"), ("plist", "application/x-plist"),
        ("lnk", "application/x-ms-shortcut"), ("url", "application/x-url"), ("webloc", "application/x-url"),
    ];
    let mut m = HashMap::with_capacity(table.len());
    for (k, v) in table {
        m.insert(*k, *v);
    }
    m
});

/// TypeByExtension returns the MIME type associated with the file extension ext
/// (with or without the leading dot, case insensitive). Falls back to
/// "application/octet-stream" when the extension is unknown.
pub fn TypeByExtension(ext: &str) -> String {
    let e = ext.trim_start_matches('.').to_ascii_lowercase();
    match DB.get(e.as_str()) {
        Some(t) => t.to_string(),
        None => DEFAULT_TYPE.to_string(),
    }
}

/// DB returns (mimeType, compressible) info for an extension; compressible is a heuristic.
pub fn DBEntry(ext: &str) -> Option<(String, bool)> {
    let e = ext.trim_start_matches('.').to_ascii_lowercase();
    DB.get(e.as_str()).map(|t| {
        let compressible = t.starts_with("text/")
            || t.contains("json")
            || t.contains("xml")
            || t.contains("javascript")
            || *t == "image/svg+xml"
            || *t == "image/bmp";
        (t.to_string(), compressible)
    })
}
