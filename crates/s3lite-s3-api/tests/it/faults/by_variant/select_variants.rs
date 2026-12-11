use super::*;

pub(crate) const SELECT_ALL: &str = "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><FileHeaderInfo>NONE</FileHeaderInfo></CSV></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
const SELECT_BAD_SQL: &str = "<SelectObjectContentRequest><Expression>select from where</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
const SELECT_NO_INPUT: &str = "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
const SELECT_JSON: &str = "<SelectObjectContentRequest><Expression>select s.a from s3object s</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><JSON><Type>LINES</Type></JSON></InputSerialization><OutputSerialization><JSON/></OutputSerialization><RequestProgress><Enabled>true</Enabled></RequestProgress></SelectObjectContentRequest>";
const SELECT_BAD_JSON: &str = "<SelectObjectContentRequest><Expression>select s.a from s3object s</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><JSON><Type>LINES</Type></JSON></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
const SELECT_GZIP: &str = "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CompressionType>GZIP</CompressionType><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
const SELECT_PARQUET: &str = "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><Parquet/></InputSerialization><OutputSerialization><JSON/></OutputSerialization></SelectObjectContentRequest>";

fn select_on(key: &'static str, document: &'static str, headers: Headers) -> impl Fn(&str) -> Req + Send + Sync + 'static {
    move |name| with_headers(Req::post(&format!("{name}/{key}")).query("select", "").query("select-type", "2"), headers).body(document)
}

pub(crate) fn select_variants() -> Vec<Case> {
    let json = after(Start::Versioned, vec![Box::new(|name| Req::put(&format!("{name}/data.json")).body("{\"a\":1}\n{\"a\":2}\n"))]);
    let json_again = after(Start::Versioned, vec![Box::new(|name| Req::put(&format!("{name}/data.json")).body("{\"a\":1}\n{\"a\":2}\n"))]);
    vec![
        case("select over text", sources(), select_on("plain.txt", SELECT_ALL, NONE)),
        case("select over text with a bad expression", sources(), select_on("plain.txt", SELECT_BAD_SQL, NONE)),
        case("select over text without an input", sources(), select_on("plain.txt", SELECT_NO_INPUT, NONE)),
        case("select over text said to be zipped", sources(), select_on("plain.txt", SELECT_GZIP, NONE)),
        case("select over text said to be a table", sources(), select_on("plain.txt", SELECT_PARQUET, NONE)),
        case("select over text with a range", sources(), select_on("plain.txt", SELECT_ALL, &[("range", "bytes=1-5")])),
        case("select over a customer key object", sources(), select_on("sealed", SELECT_ALL, SSEC)),
        case("select over a customer key object without the key", sources(), select_on("sealed", SELECT_ALL, NONE)),
        case("select over a managed key object", sources(), select_on("managed", SELECT_ALL, NONE)),
        case("select over an object that is not there", sources(), select_on("absent", SELECT_ALL, NONE)),
        case("select over lines of json", json, select_on("data.json", SELECT_JSON, NONE)),
        case("select over lines of json with another output", json_again, select_on("data.json", SELECT_BAD_JSON, NONE)),
        case("select over a multipart object", finished_upload("big.csv", NONE, NONE), select_on("big.csv", SELECT_ALL, NONE)),
        case("select over a compressed multipart object", finished_upload("big.txt", TEXT, TEXT), select_on("big.txt", SELECT_ALL, NONE)),
        case("select over a customer key multipart object", finished_upload("big.csv", SSEC, SSEC), select_on("big.csv", SELECT_ALL, SSEC)),
    ]
}

#[test]
fn the_selects_survive_every_method_of_the_object_layer_failing() {
    run(async {
        site().await.all_methods(select_variants(), &[0]).await;
    });
}

#[test]
fn the_selects_survive_a_failing_call() {
    run(async {
        site().await.all_calls(select_variants()).await;
    });
}

#[test]
fn the_selects_survive_a_failing_call_when_objects_are_compressed() {
    run(async {
        site_with(Setup { compression: true, ..Setup::full() }).await.all_calls(select_variants()).await;
    });
}
