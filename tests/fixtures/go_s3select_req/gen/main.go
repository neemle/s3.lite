// Go reference for the DOS-83 S3 Select request decoding differential test (tests/s3select_request_diff.rs).
//
// Feeds the REAL internal/s3select.NewS3Select a table of SelectObjectContent request bodies (valid and malformed: unknown
// elements, bad options, compression types, scan ranges, wrong roots, truncated / mismatched XML, non XML) and records, per
// body, the error code / message (for S3 errors) or the plain error text, and the parsed input / output formats on success.
// Regenerate with scripts/gen_go_s3select_req.sh (Docker + silo-gomod volume).
package main

import (
	"encoding/json"
	"fmt"
	"os"
	"strings"

	"github.com/minio/minio/internal/s3select"
)

type result struct {
	XML  string `json:"xml"`
	OK   bool   `json:"ok"`
	Code string `json:"code,omitempty"`
	Msg  string `json:"msg,omitempty"`
}

type coder interface {
	ErrorCode() string
	ErrorMessage() string
}

func req(in, out, extra string) string {
	return `<SelectRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType>` +
		`<InputSerialization>` + in + `</InputSerialization><OutputSerialization>` + out + `</OutputSerialization>` + extra + `</SelectRequest>`
}

func run(x string) result {
	_, err := s3select.NewS3Select(strings.NewReader(x))
	if err == nil {
		return result{XML: x, OK: true}
	}
	if c, ok := err.(coder); ok {
		return result{XML: x, Code: c.ErrorCode(), Msg: c.ErrorMessage()}
	}
	return result{XML: x, Code: "?", Msg: err.Error()}
}

func main() {
	var cases []string
	csvOpts := []string{"<FileHeaderInfo>NONE</FileHeaderInfo>", "<FileHeaderInfo>use</FileHeaderInfo>", "<FileHeaderInfo>IGNORE</FileHeaderInfo>",
		"<FileHeaderInfo>BOGUS</FileHeaderInfo>", "<FileHeaderInfo></FileHeaderInfo>", "<FieldDelimiter>;</FieldDelimiter>", "<FieldDelimiter></FieldDelimiter>",
		"<RecordDelimiter>\r\n</RecordDelimiter>", "<RecordDelimiter></RecordDelimiter>", "<QuoteCharacter>'</QuoteCharacter>", "<QuoteCharacter>ab</QuoteCharacter>",
		"<QuoteCharacter></QuoteCharacter>", "<QuoteEscapeCharacter>\\</QuoteEscapeCharacter>", "<QuoteEscapeCharacter>ab</QuoteEscapeCharacter>",
		"<QuoteEscapeCharacter></QuoteEscapeCharacter>", "<Comments>#</Comments>", "<Comments></Comments>", "<AllowQuotedRecordDelimiter>TRUE</AllowQuotedRecordDelimiter>",
		"<AllowQuotedRecordDelimiter>false</AllowQuotedRecordDelimiter>", "<AllowQuotedRecordDelimiter>bogus</AllowQuotedRecordDelimiter>",
		"<AllowQuotedRecordDelimiter>1</AllowQuotedRecordDelimiter>", "<AllowQuotedRecordDelimiter></AllowQuotedRecordDelimiter>", "<Foo>1</Foo>", "<FileHeaderInfo>USE</FileHeaderInfo><Foo/>"}
	for _, o := range csvOpts {
		cases = append(cases, req("<CSV>"+o+"</CSV>", "<CSV/>", ""))
	}
	for _, t := range []string{"DOCUMENT", "LINES", "document", "lines", "BOGUS", ""} {
		cases = append(cases, req("<JSON><Type>"+t+"</Type></JSON>", "<JSON/>", ""))
	}
	cases = append(cases, req("<JSON/>", "<JSON/>", ""), req("<JSON><Type>LINES</Type><Foo>1</Foo></JSON>", "<JSON/>", ""))
	for _, c := range []string{"NONE", "GZIP", "BZIP2", "ZSTD", "LZ4", "SNAPPY", "S2", "gzip", "DEFLATE", "", "FOO"} {
		cases = append(cases, req("<CompressionType>"+c+"</CompressionType><CSV/>", "<CSV/>", ""))
		cases = append(cases, req("<CompressionType>"+c+"</CompressionType><Parquet/>", "<CSV/>", ""))
	}
	cases = append(cases, req("<Parquet/>", "<CSV/>", ""), req("<Parquet><Foo/></Parquet>", "<JSON/>", ""))
	for _, o := range []string{"<CSV/>", "<CSV><QuoteFields>ALWAYS</QuoteFields></CSV>", "<CSV><QuoteFields>BOGUS</QuoteFields></CSV>",
		"<CSV><RecordDelimiter>;</RecordDelimiter></CSV>", "<CSV><FieldDelimiter></FieldDelimiter></CSV>", "<CSV><QuoteCharacter></QuoteCharacter></CSV>",
		"<CSV><QuoteCharacter>ab</QuoteCharacter></CSV>", "<CSV><QuoteEscapeCharacter>ab</QuoteEscapeCharacter></CSV>", "<CSV><QuoteEscapeCharacter></QuoteEscapeCharacter></CSV>",
		"<CSV><Foo>1</Foo></CSV>", "<JSON/>", "<JSON><RecordDelimiter>;</RecordDelimiter></JSON>", "<JSON><RecordDelimiter>abc</RecordDelimiter></JSON>",
		"<JSON><Foo>1</Foo></JSON>", "<Parquet/>", "<Foo/>", "", "<CSV/><JSON/>"} {
		cases = append(cases, req("<CSV/>", o, ""))
	}
	cases = append(cases, req("", "<CSV/>", ""), req("<CSV/><JSON><Type>LINES</Type></JSON>", "<CSV/>", ""), req("<CSV/><Parquet/>", "<CSV/>", ""))
	for _, s := range []string{"<Start>0</Start><End>10</End>", "<Start>5</Start>", "<End>5</End>", "<Start>10</Start><End>5</End>", "", "<Start>-1</Start>", "<Start>x</Start>", "<End>99999999999999999999</End>"} {
		cases = append(cases, req("<CSV/>", "<CSV/>", "<ScanRange>"+s+"</ScanRange>"))
	}
	cases = append(cases, req("<CSV/>", "<CSV/>", "<RequestProgress><Enabled>true</Enabled></RequestProgress>"),
		req("<CSV/>", "<CSV/>", "<RequestProgress><Enabled>bogus</Enabled></RequestProgress>"),
		req("<CSV/>", "<CSV/>", "<RequestProgress><Foo/></RequestProgress>"), req("<CSV/>", "<CSV/>", "<Foo>bar</Foo>"))
	for _, et := range []string{"SQL", "sql", "PQL", "", "Sql "} {
		cases = append(cases, `<SelectRequest><Expression>select * from s3object</Expression><ExpressionType>`+et+`</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectRequest>`)
	}
	for _, ex := range []string{"", "select", "select * from other", "select count(*), a from s3object", "select a from s3object where a is"} {
		cases = append(cases, `<SelectRequest><Expression>`+ex+`</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectRequest>`)
	}
	body := `<Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization>`
	for _, root := range []string{"SelectRequest", "SelectObjectContentRequest", "Foo", "selectrequest"} {
		cases = append(cases, "<"+root+">"+body+"</"+root+">")
	}
	cases = append(cases,
		`<SelectRequest xmlns="http://s3.amazonaws.com/doc/2006-03-01/">`+body+`</SelectRequest>`,
		`<?xml version="1.0" encoding="UTF-8"?><SelectRequest>`+body+`</SelectRequest>`,
		`<SelectRequest><Expression>select 1 from s3object</Expression>`+body+`</SelectRequest>`,
		"", " ", "hello", "<", "<SelectRequest>", "<SelectRequest><Expression>", "<SelectRequest>"+body, "<SelectRequest>\n<Expression>\nselect\n", "<SelectRequest/>", "<a><b></a></b>",
		"<SelectRequest>"+body+"</Foo>", "<SelectRequest>\n"+body+"\n</Foo>", "</SelectRequest>", "<SelectRequest>"+body+"</SelectRequest><x/>", "<SelectRequest>"+body+"</SelectRequest>garbage",
		"<SelectRequest><Expression>&unknown;</Expression></SelectRequest>", "<SelectRequest><Expression>a &amp; b</Expression></SelectRequest>")
	// round 3: what the encoding/xml token stream decides before the typed decode: repeated elements (the last one wins), numbers,
	// entities, comments / CDATA / directives, declarations, attributes, name spaces, bytes the decoder refuses
	tail := `<ExpressionType>SQL</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization>`
	sel := func(inner string) string { return "<SelectRequest>" + inner + "</SelectRequest>" }
	for _, extra := range []string{
		"<ExpressionType>SQL</ExpressionType>", "<ExpressionType>bogus</ExpressionType>", "<Expression>select 1 from s3object</Expression>",
		"<Expression>select</Expression>", "<InputSerialization><JSON><Type>LINES</Type></JSON></InputSerialization>",
		"<InputSerialization><Parquet/></InputSerialization>", "<InputSerialization><CSV/><JSON><Type>LINES</Type></JSON></InputSerialization>",
		"<OutputSerialization><JSON/></OutputSerialization>", "<OutputSerialization><CSV/><JSON/></OutputSerialization>",
		"<RequestProgress><Enabled>true</Enabled></RequestProgress><RequestProgress><Enabled>x</Enabled></RequestProgress>",
		"<RequestProgress><Enabled> true </Enabled></RequestProgress>", "<RequestProgress><Enabled>TRUE</Enabled></RequestProgress>",
		"<RequestProgress><Enabled>t</Enabled></RequestProgress>", "<RequestProgress><Enabled>yes</Enabled></RequestProgress>",
		"<RequestProgress><Enabled></Enabled></RequestProgress>", "<RequestProgress/>",
		"<ScanRange><Start>1</Start></ScanRange><ScanRange><End>9</End></ScanRange>", "<ScanRange><Start>1</Start><Start>2</Start></ScanRange>",
		"<ScanRange><Start> 5 </Start></ScanRange>", "<ScanRange><Start>+5</Start></ScanRange>", "<ScanRange><Start>1e3</Start></ScanRange>",
		"<ScanRange><Start>18446744073709551615</Start></ScanRange>", "<ScanRange><Start>18446744073709551616</Start></ScanRange>",
		"<ScanRange><Start></Start></ScanRange>", "<ScanRange><Start/></ScanRange>", "<ScanRange/>", "<ScanRange><End>-0</End></ScanRange>",
		"<ScanRange><Start>0x10</Start></ScanRange>", "<ScanRange><Start>1_0</Start></ScanRange>", "<ScanRange><Start>1</Start>x<End>2</End></ScanRange>",
		"<ScanRange><Start>9223372036854775808</Start></ScanRange>", "<ScanRange><End>9223372036854775808</End></ScanRange>",
		"<ScanRange><Start>1</Start><End>x</End></ScanRange>", "<ScanRange><Start>-1</Start><End>1</End></ScanRange>",
		"<!-- c --><Unknown><Nested>1</Nested></Unknown>", "<![CDATA[x]]>", "text&amp;more", "&unknown;", "&#65;", "&#x41;", "&#xZZ;", "&#;", "&amp", "&",
		"&#1114112;", "&#0;", "&#xD800;", "&#x10FFFF;", "&lt;&gt;&amp;&apos;&quot;", "&Amp;", "&a b;", "&#x;", "&#xAG;", "& ;",
		"<a:Unknown xmlns:a=\"u\"/>", "<Unknown a=\"1\" b='2'/>", "<Unknown a=1/>", "<Unknown a/>", "<Unknown a=\"1\" a=\"2\"/>", "<Unknown a=\"<\"/>",
		"<Unknown a=\"&bad;\"/>", "<Unknown/ >", "<Unknown></Unknown >", "<Unknown></ Unknown>", "<1a/>", "<a:b:c/>", "<:a/>", "<a:/>", "<a b=\"x\"c=\"y\"/>",
		"<!-- a -- b -->", "<!-->", "<!- x>", "<![CDATA[ unterminated", "<![CDAT[x]]>", "<![if x]>", "<!DOCTYPE x [<!ENTITY a \"b\">]>",
		"<!DOCTYPE x [<!-- c --><!ENTITY a \"b>\">]>", "<!DOCTYPE", "<?pi data?>", "<?xml version=\"1.0\"?>", "<?pi", "<?>", "<? x?>",
		"<Unknown>]]></Unknown>", "<Unknown>a]]>b</Unknown>", "\x01", "<Unknown>\x01</Unknown>", 
		"<Unknown>\ufffe</Unknown>", "\r\n", "<Unknown>\r\n\r</Unknown>", "<Unknown>a\x00b</Unknown>", "<Unknown>\t</Unknown>",
	} {
		cases = append(cases, sel("<Expression>select * from s3object</Expression>"+tail+extra))
	}
	for _, raw := range []string{
		`<?xml version="1.0" encoding="ISO-8859-1"?>` + sel(body), `<?xml version="1.0" encoding="utf-8"?>` + sel(body), `<?xml version="1.0" encoding="UTF-16"?>` + sel(body),
		`<?xml version="2.0"?>` + sel(body), `<?xml version="1.1" encoding="UTF-8"?>` + sel(body), `<?xml encoding='UTF-8' version='1.0'?>` + sel(body),
		`<?xml version="1.0" encoding="UTF-8" standalone="yes"?>` + sel(body), `<?xml?>` + sel(body), `<?xml version=1.0?>` + sel(body),
		"\ufeff" + sel(body), "\xef\xbb\xbf" + sel(body), "  \n\t " + sel(body), "<!-- lead -->" + sel(body), "text" + sel(body), "&amp;" + sel(body),
		`<SelectRequest xmlns:a="u" a:x="1">` + body + `</SelectRequest>`, `<a:SelectRequest xmlns:a="u">` + body + `</a:SelectRequest>`,
		`<a:SelectRequest xmlns:a="u">` + body + `</SelectRequest>`, `<SelectRequest xmlns:a="u">` + body + `</a:SelectRequest>`,
		`<SelectRequest xmlns="urn:x">` + body + `</SelectRequest>`, `<SelectRequest xmlns="urn:x"><a:Expression xmlns:a="urn:y">x</a:Expression></SelectRequest>`,
		`<SelectRequest xmlns="">` + body + `</SelectRequest>`, `<SelectRequest xml:lang="en">` + body + `</SelectRequest>`,
		`<SelectRequest a=1>` + body + `</SelectRequest>`, `<SelectRequest a>` + body + `</SelectRequest>`, `<SelectRequest a="1" b='2'>` + body + `</SelectRequest>`,
		`<SelectRequest a="1"b="2">` + body + `</SelectRequest>`, `<SelectRequest ` + body, `<SelectRequest/ >`, `<SelectRequest></SelectRequest >`,
		`<SelectRequest>` + body + `</SelectRequest`, `<SelectRequest>` + body + `</`, `<SelectRequest>` + body + `<`, `<SelectRequest>` + body + `<!--`,
		`<SelectRequest>` + body + `</SelectRequest></x>`, `<SelectRequest>` + body + `</SelectRequest><`, `</x>` + sel(body), `<x></y>`, `<x><y></x>`, `<x><y/></z>`,
		`<SelectRequest>` + body + `</SelectRequest>` + "\xff",
		`<SelectRequest><Expression>select * from s3object` + "\n" + `</Expression>` + tail + `</SelectRequest>`,
		`<SelectRequest><Expression> select * from s3object </Expression>` + tail + `</SelectRequest>`,
		"<SelectRequest><Expression>select * from s3object</Expression><ExpressionType>\nSQL\n</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectRequest>",
		`<SelectRequest><Expression>select * from s3object</Expression><ExpressionType><![CDATA[SQL]]></ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression><ExpressionType>S<!-- c -->QL</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression><ExpressionType>S<x>y</x>QL</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CSV><FieldDelimiter>	</FieldDelimiter></CSV></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CSV><RecordDelimiter>` + "\r\n" + `</RecordDelimiter></CSV></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo><FileHeaderInfo>NONE</FileHeaderInfo></CSV></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo><Bogus/></CSV></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CSV><Comments>#<!-- c --></Comments></CSV></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CSV>text<FileHeaderInfo>USE</FileHeaderInfo>more</CSV></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CSV><FieldDelimiter><x/></FieldDelimiter></CSV></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CSV><AllowQuotedRecordDelimiter> true </AllowQuotedRecordDelimiter></CSV></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CSV><AllowQuotedRecordDelimiter>x</AllowQuotedRecordDelimiter></CSV></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><JSON><Type>LINES</Type><Type>DOCUMENT</Type></JSON></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><JSON><Type> LINES </Type></JSON></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<OutputSerialization><JSON><RecordDelimiter>` + "\r\n" + `</RecordDelimiter></JSON></OutputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<OutputSerialization><CSV><FieldDelimiter> </FieldDelimiter></CSV></OutputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CompressionType>gzip</CompressionType><CompressionType>FOO</CompressionType><CSV/></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CompressionType> GZIP </CompressionType><CSV/></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CompressionType><x/>GZIP</CompressionType><CSV/></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><CompressionType>GZIP</CompressionType><Parquet/></InputSerialization></SelectRequest>`,
		`<SelectRequest><Expression>select * from s3object</Expression>` + tail + `<InputSerialization><Parquet>x</Parquet></InputSerialization></SelectRequest>`,
	} {
		cases = append(cases, raw)
	}
	var out []result
	seen := map[string]bool{}
	for _, c := range cases {
		if seen[c] {
			continue
		}
		seen[c] = true
		out = append(out, run(c))
	}
	enc := json.NewEncoder(os.Stdout)
	enc.SetEscapeHTML(false)
	enc.SetIndent("", " ")
	if err := enc.Encode(out); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
