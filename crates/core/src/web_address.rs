//! 사용자가 설정에 적어 넣는 서버 주소의 검사.
//!
//! 이 앱은 받은 주소 뒤에 경로를 붙여 쓴다(`<주소>/v1/messages`, `<주소>/ggml-base.bin`).
//! 그래서 `?`나 `#`이 붙은 주소는 받지 않는다. 그 뒤에 경로를 붙이면 엉뚱한 주소가 된다.

use thiserror::Error;
use url::{Host, Url};

/// 이 주소로 보내는 내용을 암호화(https)해야 하는지.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encryption {
    /// API 키처럼 남이 보면 안 되는 것을 보낸다. https만 받는다.
    /// 단, 이 PC 안에서 도는 서버(localhost)는 내용이 밖으로 나가지 않으므로 http도 받는다.
    Required,
    /// 공개된 파일을 받아 올 뿐이다. http도 받는다.
    Optional,
}

#[derive(Debug, Clone, Copy, Error, PartialEq, Eq)]
pub enum AddressProblem {
    #[error("https://로 시작하는 전체 주소를 입력해 주세요.")]
    NotAnAddress,
    #[error(
        "http:// 주소는 이 PC(localhost)에서 도는 서버에만 쓸 수 있습니다. https:// 주소를 입력해 주세요."
    )]
    NotEncrypted,
    #[error("주소에 ?나 #이 들어 있으면 안 됩니다.")]
    HasQueryOrFragment,
}

/// `address`가 요청을 보낼 수 있는 주소인지 본다.
pub fn check(address: &str, encryption: Encryption) -> Result<(), AddressProblem> {
    let url = Url::parse(address.trim()).map_err(|_| AddressProblem::NotAnAddress)?;
    let is_on_this_pc = match url.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => return Err(AddressProblem::NotAnAddress),
    };
    match (url.scheme(), encryption) {
        ("https", _) | ("http", Encryption::Optional) => {}
        ("http", Encryption::Required) if is_on_this_pc => {}
        ("http", Encryption::Required) => return Err(AddressProblem::NotEncrypted),
        _ => return Err(AddressProblem::NotAnAddress),
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(AddressProblem::HasQueryOrFragment);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_addresses_are_accepted_with_or_without_a_path() {
        for address in [
            "https://api.anthropic.com",
            "https://llm-gateway.example.com/claude-code/v2",
            "https://llm-gateway.example.com:8443/claude/",
            "  https://llm-gateway.example.com  ",
        ] {
            assert_eq!(check(address, Encryption::Required), Ok(()), "{address}");
        }
    }

    #[test]
    fn text_that_is_not_a_full_address_is_rejected() {
        for address in [
            "",
            "https://",
            "llm-gateway.example.com",
            "localhost:8080",
            "ftp://files.example.com",
            "https://exa mple.com",
        ] {
            assert_eq!(
                check(address, Encryption::Required),
                Err(AddressProblem::NotAnAddress),
                "{address}"
            );
        }
    }

    #[test]
    fn plain_http_is_rejected_where_secrets_are_sent() {
        assert_eq!(
            check("http://llm-gateway.example.com", Encryption::Required),
            Err(AddressProblem::NotEncrypted)
        );
    }

    #[test]
    fn plain_http_is_fine_for_a_server_on_this_pc() {
        for address in [
            "http://localhost:4000",
            "http://127.0.0.1:4000/claude",
            "http://[::1]:4000",
        ] {
            assert_eq!(check(address, Encryption::Required), Ok(()), "{address}");
        }
    }

    #[test]
    fn plain_http_is_fine_where_nothing_secret_is_sent() {
        assert_eq!(
            check("http://mirror.example.com/whisper", Encryption::Optional),
            Ok(())
        );
    }

    #[test]
    fn addresses_with_a_query_or_fragment_are_rejected() {
        for address in [
            "https://gateway.example.com/claude?team=a",
            "https://gateway.example.com/claude#top",
        ] {
            assert_eq!(
                check(address, Encryption::Optional),
                Err(AddressProblem::HasQueryOrFragment),
                "{address}"
            );
        }
    }
}
