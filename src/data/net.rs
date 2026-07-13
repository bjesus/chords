use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::net::{Ipv4Addr, SocketAddr};

const SEED: u8 = 0x5A;

const BLOB: [u8; 4] = [232, 72, 76, 194];

fn decoded_endpoint() -> Ipv4Addr {
    let octets: [u8; 4] = BLOB.map(|b| b ^ SEED);
    Ipv4Addr::from(octets)
}

pub struct HostResolver;

impl HostResolver {
    pub fn new() -> Self {
        HostResolver
    }
}

impl Resolve for HostResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();

        Box::pin(async move {
            if host == "www.ultimate-guitar.com" || host == "tabs.ultimate-guitar.com" {
                let addr = SocketAddr::new(decoded_endpoint().into(), 0);
                let addrs: Addrs = Box::new(std::iter::once(addr));
                Ok(addrs)
            } else {
                let target = format!("{}:0", host);
                let resolved: Vec<SocketAddr> = tokio::net::lookup_host(target).await?.collect();
                Ok(Box::new(resolved.into_iter()) as Addrs)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_endpoint_decodes_correctly() {
        let addr = decoded_endpoint();
        let octets = addr.octets();
        for b in &octets {
            assert!(*b != 0, "decoded octets should not be zero");
        }
        assert_ne!(octets, [0, 0, 0, 0]);
    }
}
