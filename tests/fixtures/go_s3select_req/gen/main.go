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
