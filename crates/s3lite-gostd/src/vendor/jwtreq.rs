//! vendor shim `jwtreq` (owner: G2) -- port of github.com/golang-jwt/jwt/v4/request (token extractors).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use super::net_http::Request;

/// ErrNoTokenInRequest is returned when the token is not present in the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoTokenInRequest;
impl std::fmt::Display for NoTokenInRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no token present in request")
    }
}
impl std::error::Error for NoTokenInRequest {}
pub const ErrNoTokenInRequest: NoTokenInRequest = NoTokenInRequest;

/// `err == request.ErrNoTokenInRequest` / `errors.Is(err, request.ErrNoTokenInRequest)`
pub fn is_ErrNoTokenInRequest(err: &anyhow::Error) -> bool {
    s3lite_errkit::find::<_, NoTokenInRequest>(&err).is_some()
}

/// Extractor is an interface for extracting a token from an HTTP request. The ExtractToken method should return a token
/// string or an error. If no token is present, you must return ErrNoTokenInRequest.
pub trait Extractor {
    fn ExtractToken(&self, req: &Request) -> Result<String>;
}

/// HeaderExtractor is an extractor for finding a token in a header. Looks at each specified header in order until there's
/// a match.
#[derive(Debug, Clone, Default)]
pub struct HeaderExtractor(pub Vec<String>);

impl HeaderExtractor {
    pub fn ExtractToken(&self, req: &Request) -> Result<String> {
        // loop over header names and return the first one that contains data
        for header in self.0.iter() {
            let ah = req.Header.Get(header);
            if ah != "" {
                return Ok(ah);
            }
        }
        Err(anyhow::Error::new(ErrNoTokenInRequest))
    }
}
impl Extractor for HeaderExtractor {
    fn ExtractToken(&self, req: &Request) -> Result<String> {
        HeaderExtractor::ExtractToken(self, req)
    }
}

/// ArgumentExtractor extracts a token from request arguments. This includes a POSTed form or GET URL arguments.
/// Argument names are tried in order until there's a match. This extractor calls `ParseMultipartForm` on the request.
#[derive(Debug, Clone, Default)]
pub struct ArgumentExtractor(pub Vec<String>);

impl ArgumentExtractor {
    pub fn ExtractToken(&self, req: &Request) -> Result<String> {
        // Make sure form is parsed (on a shallow clone: bodies are shared, forms are filled in on the clone).
        let mut r = req.clone();
        let _ = r.ParseMultipartForm(10e6 as i64);
        // loop over arg names and return the first one that contains data
        for arg in self.0.iter() {
            let ah = r.Form.Get(arg);
            if ah != "" {
                return Ok(ah);
            }
        }
        Err(anyhow::Error::new(ErrNoTokenInRequest))
    }
}
impl Extractor for ArgumentExtractor {
    fn ExtractToken(&self, req: &Request) -> Result<String> {
        ArgumentExtractor::ExtractToken(self, req)
    }
}

/// MultiExtractor tries Extractors in order until one returns a token string or an error occurs.
pub struct MultiExtractor(pub Vec<Box<dyn Extractor + Send + Sync>>);

impl MultiExtractor {
    pub fn ExtractToken(&self, req: &Request) -> Result<String> {
        // loop over extractors and return the first one that contains data
        for extractor in self.0.iter() {
            match extractor.ExtractToken(req) {
                Ok(tok) => return Ok(tok),
                Err(err) => {
                    if is_ErrNoTokenInRequest(&err) {
                        continue;
                    }
                    return Err(err);
                }
            }
        }
        Err(anyhow::Error::new(ErrNoTokenInRequest))
    }
}
impl Extractor for MultiExtractor {
    fn ExtractToken(&self, req: &Request) -> Result<String> {
        MultiExtractor::ExtractToken(self, req)
    }
}

/// PostExtractionFilter wraps an Extractor in this to post-process the value before it's handed off. See
/// AuthorizationHeaderExtractor for an example.
pub struct PostExtractionFilter {
    pub Extractor: Box<dyn Extractor + Send + Sync>,
    pub Filter: Box<dyn Fn(&str) -> Result<String> + Send + Sync>,
}

impl PostExtractionFilter {
    pub fn ExtractToken(&self, req: &Request) -> Result<String> {
        let tok = self.Extractor.ExtractToken(req)?;
        (self.Filter)(&tok)
    }
}
impl Extractor for PostExtractionFilter {
    fn ExtractToken(&self, req: &Request) -> Result<String> {
        PostExtractionFilter::ExtractToken(self, req)
    }
}

fn stripBearerPrefixFromTokenString(tok: &str) -> Result<String> {
    // Should be a bearer token
    if tok.len() > 6 && tok.is_char_boundary(7) && tok[0..7].to_uppercase() == "BEARER " {
        return Ok(tok[7..].to_string());
    }
    Ok(tok.to_string())
}

/// AuthorizationHeaderExtractor extracts a bearer token from Authorization header. Uses PostExtractionFilter to strip
/// "Bearer " prefix from the token. (A unit-struct const so `AuthorizationHeaderExtractor.ExtractToken(req)` works.)
#[derive(Debug, Clone, Copy, Default)]
pub struct AuthorizationHeaderExtractorT;
pub const AuthorizationHeaderExtractor: AuthorizationHeaderExtractorT = AuthorizationHeaderExtractorT;

impl AuthorizationHeaderExtractorT {
    pub fn ExtractToken(&self, req: &Request) -> Result<String> {
        let tok = HeaderExtractor(vec!["Authorization".to_string()]).ExtractToken(req)?;
        stripBearerPrefixFromTokenString(&tok)
    }
}
impl Extractor for AuthorizationHeaderExtractorT {
    fn ExtractToken(&self, req: &Request) -> Result<String> {
        AuthorizationHeaderExtractorT::ExtractToken(self, req)
    }
}

/// OAuth2Extractor is an interface of extracting a token from an Authorization header or the "access_token" argument.
/// (Go: `OAuth2Extractor = &MultiExtractor{AuthorizationHeaderExtractor, ArgumentExtractor{"access_token"}}`.)
#[derive(Debug, Clone, Copy, Default)]
pub struct OAuth2ExtractorT;
pub const OAuth2Extractor: OAuth2ExtractorT = OAuth2ExtractorT;

impl OAuth2ExtractorT {
    pub fn ExtractToken(&self, req: &Request) -> Result<String> {
        MultiExtractor(vec![Box::new(AuthorizationHeaderExtractor), Box::new(ArgumentExtractor(vec!["access_token".to_string()]))]).ExtractToken(req)
    }
}
impl Extractor for OAuth2ExtractorT {
    fn ExtractToken(&self, req: &Request) -> Result<String> {
        OAuth2ExtractorT::ExtractToken(self, req)
    }
}

/// BearerExtractor extracts a token from the Authorization header, requiring the "Bearer " prefix (deprecated in Go in
/// favour of AuthorizationHeaderExtractor).
#[derive(Debug, Clone, Copy, Default)]
pub struct BearerExtractor;

impl BearerExtractor {
    pub fn ExtractToken(&self, req: &Request) -> Result<String> {
        let tokenString = HeaderExtractor(vec!["Authorization".to_string()]).ExtractToken(req)?;
        if tokenString.len() > 6 && tokenString.is_char_boundary(7) && tokenString[0..7].to_uppercase() == "BEARER " {
            return Ok(tokenString[7..].to_string());
        }
        Err(anyhow::Error::new(ErrNoTokenInRequest))
    }
}
impl Extractor for BearerExtractor {
    fn ExtractToken(&self, req: &Request) -> Result<String> {
        BearerExtractor::ExtractToken(self, req)
    }
}
