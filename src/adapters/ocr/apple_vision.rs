use async_trait::async_trait;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString};
use objc2_vision::{
    VNImageOption, VNImageRequestHandler, VNRecognizeTextRequest, VNRecognizedTextObservation,
    VNRequest, VNRequestTextRecognitionLevel,
};

use crate::domain::language::LanguageCode;
use crate::ports::on_device_ocr::{OnDeviceOcr, OnDeviceOcrError};

pub struct AppleVisionOcr {
    recognition_languages: Vec<String>,
    use_language_correction: bool,
}

impl AppleVisionOcr {
    /// Construct an Apple Vision adapter biased toward `primary`.
    ///
    /// `primary` is placed first in `VNRecognizeTextRequest.recognitionLanguages`
    /// so Vision treats it as the preferred recognition language. English ("en")
    /// is appended as a fallback unless `primary` already resolves to it — Vision
    /// supports multiple hints and uses the order to break ties.
    pub fn new(primary: &LanguageCode) -> Self {
        let primary_tag = primary.as_str().to_owned();
        let mut recognition_languages = vec![primary_tag.clone()];
        if !primary_tag.eq_ignore_ascii_case("en") {
            recognition_languages.push("en".to_owned());
        }
        Self {
            recognition_languages,
            use_language_correction: true,
        }
    }

    pub fn with_language_correction(mut self, enabled: bool) -> Self {
        self.use_language_correction = enabled;
        self
    }

    #[cfg(test)]
    pub(crate) fn recognition_languages(&self) -> &[String] {
        &self.recognition_languages
    }
}

#[async_trait]
impl OnDeviceOcr for AppleVisionOcr {
    async fn recognize(&self, png_bytes: &[u8]) -> Result<String, OnDeviceOcrError> {
        let png = png_bytes.to_vec();
        let languages = self.recognition_languages.clone();
        let correction = self.use_language_correction;

        tokio::task::spawn_blocking(move || recognize_blocking(&png, &languages, correction))
            .await
            .map_err(|e| OnDeviceOcrError::Backend(format!("join: {e}")))?
    }
}

fn recognize_blocking(
    png_bytes: &[u8],
    languages: &[String],
    use_correction: bool,
) -> Result<String, OnDeviceOcrError> {
    let data: Retained<NSData> = NSData::with_bytes(png_bytes);
    let options: Retained<NSDictionary<VNImageOption, AnyObject>> = NSDictionary::new();
    let handler = VNImageRequestHandler::initWithData_options(
        VNImageRequestHandler::alloc(),
        &data,
        &options,
    );

    let request: Retained<VNRecognizeTextRequest> =
        unsafe { VNRecognizeTextRequest::init(VNRecognizeTextRequest::alloc()) };
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    request.setUsesLanguageCorrection(use_correction);
    if !languages.is_empty() {
        let ns_strings: Vec<Retained<NSString>> =
            languages.iter().map(|s| NSString::from_str(s)).collect();
        let refs: Vec<&NSString> = ns_strings.iter().map(|r| r.as_ref()).collect();
        let array = NSArray::from_slice(&refs);
        request.setRecognitionLanguages(&array);
    }

    let request_as_base: &VNRequest = request.as_ref();
    let requests = NSArray::from_slice(&[request_as_base]);
    handler
        .performRequests_error(&requests)
        .map_err(|err| OnDeviceOcrError::Backend(format!("performRequests: {err:?}")))?;

    let observations: Retained<NSArray<VNRecognizedTextObservation>> =
        request.results().ok_or_else(|| {
            OnDeviceOcrError::Backend("no results from VNRecognizeTextRequest".into())
        })?;

    let mut lines: Vec<String> = Vec::new();
    for obs in observations.iter() {
        let candidates = obs.topCandidates(1);
        if let Some(candidate) = candidates.iter().next() {
            let s: Retained<NSString> = candidate.string();
            let owned = s.to_string();
            if !owned.trim().is_empty() {
                lines.push(owned);
            }
        }
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn primary_language_is_first_recognition_hint() {
        let lang = LanguageCode::new("ja-JP").unwrap();
        let ocr = AppleVisionOcr::new(&lang);
        let langs = ocr.recognition_languages();
        assert_eq!(langs.first().map(String::as_str), Some("ja-jp"));
    }

    #[test]
    fn english_is_appended_as_fallback() {
        let lang = LanguageCode::new("ja").unwrap();
        let ocr = AppleVisionOcr::new(&lang);
        let langs = ocr.recognition_languages();
        assert_eq!(langs, &["ja".to_owned(), "en".to_owned()]);
    }

    #[test]
    fn english_primary_is_not_duplicated() {
        let lang = LanguageCode::new("en").unwrap();
        let ocr = AppleVisionOcr::new(&lang);
        let langs = ocr.recognition_languages();
        assert_eq!(langs, &["en".to_owned()]);
    }
}
