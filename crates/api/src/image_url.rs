//! Turns stored image ids into URLs a client can load.
//!
//! Profile images are stored as a bare Cloudflare Images id. Clients can only
//! display a URL, so responses that show a person carry both the id and the
//! URL built here. The delivery base comes from `CLOUDFLARE_IMAGES_DELIVERY_URL`
//! and is shared with the media adapter, so both build the same address.

/// Builds public image URLs from a Cloudflare Images delivery base such as
/// `https://imagedelivery.net/<account_hash>`.
#[derive(Debug, Clone)]
pub struct ImageUrls {
    delivery_base: String,
}

impl ImageUrls {
    /// Wrap the delivery base. A trailing slash is ignored.
    pub fn new(delivery_base: impl Into<String>) -> Self {
        Self {
            delivery_base: delivery_base.into().trim_end_matches('/').to_string(),
        }
    }

    /// The public URL of a profile image, or `None` if there is no image.
    ///
    /// A value that is already an absolute `http(s)` URL is returned as is, so
    /// profiles imported with a full URL don't get a second base glued on.
    pub fn profile_image(&self, image_id: Option<&str>) -> Option<String> {
        let id = image_id?.trim();
        if id.is_empty() {
            return None;
        }
        if id.starts_with("https://") || id.starts_with("http://") {
            return Some(id.to_string());
        }
        Some(format!("{}/{}/public", self.delivery_base, id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls() -> ImageUrls {
        ImageUrls::new("https://imagedelivery.net/acct/")
    }

    #[test]
    fn an_id_becomes_a_public_delivery_url() {
        assert_eq!(
            urls().profile_image(Some("c24e6312-90c8-4d2e-c910-57a921483400")),
            Some(
                "https://imagedelivery.net/acct/c24e6312-90c8-4d2e-c910-57a921483400/public"
                    .to_string()
            )
        );
    }

    #[test]
    fn no_image_means_no_url() {
        assert_eq!(urls().profile_image(None), None);
        assert_eq!(urls().profile_image(Some("  ")), None);
    }

    #[test]
    fn an_existing_absolute_url_is_left_alone() {
        assert_eq!(
            urls().profile_image(Some("https://cdn.example.com/a.jpg")),
            Some("https://cdn.example.com/a.jpg".to_string())
        );
    }
}
