use async_trait::async_trait;
use windows::Globalization::Language;
use windows::Graphics::Imaging::BitmapDecoder;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::core::HSTRING;

use crate::domain::language::LanguageCode;
use crate::ports::on_device_ocr::{OnDeviceOcr, OnDeviceOcrError};

/// Windows on-device OCR adapter wrapping `Windows.Media.Ocr` (WinRT).
///
/// First entry in `recognition_languages` is the BCP-47 tag passed to
/// `OcrEngine::TryCreateFromLanguage`. If the language pack is not
/// installed, `recognize` returns `OnDeviceOcrError::LanguageNotInstalled`.
/// English is appended as a fallback so callers needn't worry about the
/// missing-pack case for ASCII content.
pub struct WinRtOcr {
    recognition_languages: Vec<String>,
}

impl WinRtOcr {
    /// Construct a WinRT adapter biased toward `primary`.
    ///
    /// WinRT picks a single language from the list — the first installed tag
    /// wins. English ("en") is appended as a fallback unless `primary` already
    /// resolves to it.
    pub fn new(primary: &LanguageCode) -> Self {
        let primary_tag = primary.as_str().to_owned();
        let mut recognition_languages = vec![primary_tag.clone()];
        if !primary_tag.eq_ignore_ascii_case("en") {
            recognition_languages.push("en".to_owned());
        }
        Self {
            recognition_languages,
        }
    }

    #[cfg(test)]
    pub(crate) fn recognition_languages(&self) -> &[String] {
        &self.recognition_languages
    }
}

#[async_trait]
impl OnDeviceOcr for WinRtOcr {
    async fn recognize(&self, png_bytes: &[u8]) -> Result<String, OnDeviceOcrError> {
        let png = png_bytes.to_vec();
        let languages = self.recognition_languages.clone();

        tokio::task::spawn_blocking(move || recognize_blocking(&png, &languages))
            .await
            .map_err(|e| OnDeviceOcrError::Backend(format!("join: {e}")))?
    }
}

fn recognize_blocking(png_bytes: &[u8], languages: &[String]) -> Result<String, OnDeviceOcrError> {
    let requested_tag = languages
        .first()
        .map(|s| s.as_str())
        .unwrap_or("en")
        .to_owned();

    let language = Language::CreateLanguage(&HSTRING::from(requested_tag.as_str()))
        .map_err(|e| OnDeviceOcrError::Backend(format!("Language::CreateLanguage: {e}")))?;

    if !language_is_installed(&requested_tag)? {
        return Err(OnDeviceOcrError::LanguageNotInstalled(requested_tag));
    }

    let engine = OcrEngine::TryCreateFromLanguage(&language)
        .map_err(|e| OnDeviceOcrError::Backend(format!("OcrEngine::TryCreateFromLanguage: {e}")))?;

    let bitmap = decode_png_to_software_bitmap(png_bytes)?;

    let ocr_result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| OnDeviceOcrError::Backend(format!("RecognizeAsync: {e}")))?
        .join()
        .map_err(|e| OnDeviceOcrError::Backend(format!("RecognizeAsync.join: {e}")))?;

    let text: HSTRING = ocr_result
        .Text()
        .map_err(|e| OnDeviceOcrError::Backend(format!("OcrResult::Text: {e}")))?;

    Ok(text.to_string_lossy())
}

fn language_is_installed(tag: &str) -> Result<bool, OnDeviceOcrError> {
    let available = OcrEngine::AvailableRecognizerLanguages()
        .map_err(|e| OnDeviceOcrError::Backend(format!("AvailableRecognizerLanguages: {e}")))?;

    let size = available
        .Size()
        .map_err(|e| OnDeviceOcrError::Backend(format!("IVectorView::Size: {e}")))?;

    let normalized_target = tag.to_ascii_lowercase();
    for index in 0..size {
        let lang = available
            .GetAt(index)
            .map_err(|e| OnDeviceOcrError::Backend(format!("IVectorView::GetAt: {e}")))?;
        let installed_tag: HSTRING = lang
            .LanguageTag()
            .map_err(|e| OnDeviceOcrError::Backend(format!("Language::LanguageTag: {e}")))?;
        if installed_tag
            .to_string_lossy()
            .eq_ignore_ascii_case(&normalized_target)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn decode_png_to_software_bitmap(
    png_bytes: &[u8],
) -> Result<windows::Graphics::Imaging::SoftwareBitmap, OnDeviceOcrError> {
    let stream = InMemoryRandomAccessStream::new()
        .map_err(|e| OnDeviceOcrError::Decode(format!("InMemoryRandomAccessStream::new: {e}")))?;

    {
        let writer = DataWriter::CreateDataWriter(&stream)
            .map_err(|e| OnDeviceOcrError::Decode(format!("DataWriter::CreateDataWriter: {e}")))?;
        writer
            .WriteBytes(png_bytes)
            .map_err(|e| OnDeviceOcrError::Decode(format!("DataWriter::WriteBytes: {e}")))?;
        writer
            .StoreAsync()
            .map_err(|e| OnDeviceOcrError::Decode(format!("DataWriter::StoreAsync: {e}")))?
            .join()
            .map_err(|e| OnDeviceOcrError::Decode(format!("StoreAsync.join: {e}")))?;
        writer
            .DetachStream()
            .map_err(|e| OnDeviceOcrError::Decode(format!("DataWriter::DetachStream: {e}")))?;
    }

    stream
        .Seek(0)
        .map_err(|e| OnDeviceOcrError::Decode(format!("stream.Seek: {e}")))?;

    let decoder = BitmapDecoder::CreateAsync(&stream)
        .map_err(|e| OnDeviceOcrError::Decode(format!("BitmapDecoder::CreateAsync: {e}")))?
        .join()
        .map_err(|e| OnDeviceOcrError::Decode(format!("BitmapDecoder.join: {e}")))?;

    decoder
        .GetSoftwareBitmapAsync()
        .map_err(|e| OnDeviceOcrError::Decode(format!("GetSoftwareBitmapAsync: {e}")))?
        .join()
        .map_err(|e| OnDeviceOcrError::Decode(format!("GetSoftwareBitmapAsync.join: {e}")))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn primary_language_is_first_recognition_hint() {
        let lang = LanguageCode::new("ja-JP").unwrap();
        let ocr = WinRtOcr::new(&lang);
        let langs = ocr.recognition_languages();
        assert_eq!(langs.first().map(String::as_str), Some("ja-jp"));
    }

    #[test]
    fn english_is_appended_as_fallback() {
        let lang = LanguageCode::new("ru").unwrap();
        let ocr = WinRtOcr::new(&lang);
        let langs = ocr.recognition_languages();
        assert_eq!(langs, &["ru".to_owned(), "en".to_owned()]);
    }

    #[test]
    fn english_primary_is_not_duplicated() {
        let lang = LanguageCode::new("en").unwrap();
        let ocr = WinRtOcr::new(&lang);
        let langs = ocr.recognition_languages();
        assert_eq!(langs, &["en".to_owned()]);
    }
}
