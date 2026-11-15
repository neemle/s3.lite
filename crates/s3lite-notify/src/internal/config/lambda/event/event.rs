//! PORT OF go-src/internal/config/lambda/event/event.go (80 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Identity represents access key who caused the event.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Identity {
    #[serde(rename = "type")]
    pub Type: String,
    #[serde(rename = "principalId")]
    pub PrincipalID: String,
    #[serde(rename = "accessKeyId")]
    pub AccessKeyID: String,
}

// UserRequest user request headers
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UserRequest {
    #[serde(rename = "url")]
    pub URL: String,
    // http.Header == map[string][]string
    #[serde(rename = "headers")]
    pub Headers: HashMap<String, Vec<String>>,
}

// GetObjectContext provides the necessary details to perform
// download of the object, and return back the processed response
// to the server.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GetObjectContext {
    #[serde(rename = "outputRoute")]
    pub OutputRoute: String,
    #[serde(rename = "outputToken")]
    pub OutputToken: String,
    #[serde(rename = "inputS3Url")]
    pub InputS3URL: String,
}

// Event represents lambda function event, this is undocumented in AWS S3. This
// structure bases itself on this structure but there is no binding.
//
//	{
//	  "xAmzRequestId": "a2871150-1df5-4dc9-ad9f-3da283ca1bf3",
//	  "getObjectContext": {
//	    "outputRoute": "...",
//	    "outputToken": "...",
//	    "inputS3Url": "<presignedURL>"
//	  },
//	  "configuration": { // not useful in s3.lite
//	    "accessPointArn": "...",
//	    "supportingAccessPointArn": "...",
//	    "payload": ""
//	  },
//	  "userRequest": {
//	    "url": "...",
//	    "headers": {
//	      "Host": "...",
//	      "X-Amz-Content-SHA256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
//	    }
//	  },
//	  "userIdentity": {
//	    "type": "IAMUser",
//	    "principalId": "AIDAJF5MO57RFXQCE5ZNC",
//	    "arn": "...",
//	    "accountId": "...",
//	    "accessKeyId": "AKIA3WNQJCXE2DYPAU7R"
//	  },
//	  "protocolVersion": "1.00"
//	}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Event {
    #[serde(rename = "protocolVersion")]
    pub ProtocolVersion: String,
    #[serde(rename = "getObjectContext")]
    pub GetObjectContext: Option<GetObjectContext>,
    #[serde(rename = "userIdentity")]
    pub UserIdentity: Identity,
    #[serde(rename = "userRequest")]
    pub UserRequest: UserRequest,
}
