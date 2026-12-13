//! Copy text from the screen: Apple's Vision reads the text (and any QR or
//! other barcode) in a captured area, on this Mac, with no network.

use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSArray, NSDictionary};
use objc2_vision::{
    VNDetectBarcodesRequest, VNImageRequestHandler, VNRecognizeTextRequest, VNRequest,
    VNRequestTextRecognitionLevel,
};

/// What was found in an image: barcode payloads win, since a QR code's
/// content is what the person wants; otherwise the text, in reading order.
pub fn read(image: &CGImage) -> Option<String> {
    unsafe {
        let text = VNRecognizeTextRequest::new();
        text.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        text.setUsesLanguageCorrection(true);
        text.setAutomaticallyDetectsLanguage(true);
        let codes = VNDetectBarcodesRequest::new();
        let handler = VNImageRequestHandler::initWithCGImage_options(VNImageRequestHandler::alloc(), image, &NSDictionary::new());
        let requests: Retained<NSArray<VNRequest>> =
            NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(text.clone())), Retained::into_super(Retained::into_super(codes.clone()))]);
        if let Err(e) = handler.performRequests_error(&requests) {
            eprintln!("copycat: text recognition failed: {e:?}");
            return None;
        }

        let payloads: Vec<String> = codes
            .results()
            .map(|r| r.iter().filter_map(|o| o.payloadStringValue()).map(|s| s.to_string()).collect())
            .unwrap_or_default();
        if !payloads.is_empty() {
            return Some(payloads.join("\n"));
        }

        // Vision returns lines in reading order, column by column; kept as
        // is (a plain top-to-bottom sort mixes side-by-side columns).
        let lines: Vec<(f64, f64, String)> = text
            .results()
            .map(|r| {
                r.iter()
                    .filter_map(|o| {
                        let b = o.boundingBox();
                        let best = o.topCandidates(1).firstObject()?;
                        Some((b.origin.y + b.size.height / 2.0, b.origin.x, best.string().to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let out = join_lines(lines);
        (!out.trim().is_empty()).then_some(out)
    }
}

/// Lines whose middles sit at about the same height are one row of text
/// (e.g. table cells): joined with a tab; rows with a newline.
fn join_lines(lines: Vec<(f64, f64, String)>) -> String {
    const SAME_ROW: f64 = 0.012;
    let mut out = String::new();
    let mut last_y: Option<f64> = None;
    for (y, _, s) in lines {
        match last_y {
            Some(prev) if (prev - y).abs() < SAME_ROW => out.push('\t'),
            Some(_) => out.push('\n'),
            None => {}
        }
        out.push_str(&s);
        last_y = Some(y);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_join_with_tabs_and_lines_with_newlines() {
        let lines = vec![(0.9, 0.1, "Name".into()), (0.9, 0.5, "Price".into()), (0.5, 0.1, "Total".into())];
        assert_eq!(join_lines(lines), "Name\tPrice\nTotal");
    }

    /// Reads a real picture when COPYCAT_OCR_SAMPLE names one (any image
    /// with text in it); skipped otherwise.
    #[test]
    fn reads_text_from_a_real_picture() {
        let Ok(path) = std::env::var("COPYCAT_OCR_SAMPLE") else { return };
        let bytes = std::fs::read(path).unwrap();
        let rep = objc2_app_kit::NSBitmapImageRep::imageRepWithData(&objc2_foundation::NSData::with_bytes(&bytes)).unwrap();
        let image = rep.CGImage().unwrap();
        let text = read(&image).expect("some text");
        println!("{text}");
        assert!(!text.is_empty());
    }
}
