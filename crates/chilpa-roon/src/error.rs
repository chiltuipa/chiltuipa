//! Why a frame was refused. The texts never carry the bytes of the frame: a registration
//! message holds a pairing token, and an error is printed.

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Empty, TooLarge, Unterminated, NotUtf8, FirstLine, Verb, Name, Header, TooManyHeaders,
    DuplicateHeader, RequestId, ContentLength, ContentType, BodyLength, Json,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::Empty => chilpa_i18n::t("Roon sent an empty message."),
            Self::TooLarge => chilpa_i18n::t("A message from Roon is larger than allowed."),
            Self::Unterminated => chilpa_i18n::t("A message from Roon ends before its headers do."),
            Self::NotUtf8 => chilpa_i18n::t("A message from Roon is not valid text."),
            Self::FirstLine | Self::Verb | Self::Name => chilpa_i18n::t("A message from Roon has an unreadable first line."),
            Self::Header | Self::TooManyHeaders | Self::DuplicateHeader => chilpa_i18n::t("A message from Roon has an unreadable header."),
            Self::RequestId => chilpa_i18n::t("A message from Roon has no valid request number."),
            Self::ContentLength | Self::ContentType | Self::BodyLength => chilpa_i18n::t("A message from Roon does not match its stated content."),
            Self::Json => chilpa_i18n::t("A message from Roon has a damaged body."),
        };
        f.write_str(&text)
    }
}
impl std::error::Error for Error {}
