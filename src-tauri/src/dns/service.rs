use crate::dns::driver::DnsDriver;
use crate::dns::model::DnsProvider;
use crate::dns::providers::cloudflare::CloudflareDriver;
use crate::dns::providers::godaddy::GoDaddyDriver;
use crate::dns::providers::namecheap::NamecheapDriver;
use crate::dns::providers::spaceship::SpaceshipDriver;

pub struct DnsManager;

impl DnsManager {
    pub fn driver(provider: &DnsProvider) -> Result<Box<dyn DnsDriver>, String> {
        match provider.provider.as_str() {
            "godaddy" => Ok(Box::new(GoDaddyDriver::new(
                &provider.api_key,
                &provider.api_secret,
            )?)),
            "cloudflare" => Ok(Box::new(CloudflareDriver::new(&provider.api_secret)?)),
            "namecheap" => Ok(Box::new(NamecheapDriver::new(&provider.api_key, &provider.api_secret)?)),
            "spaceship" => Ok(Box::new(SpaceshipDriver::new(&provider.api_key, &provider.api_secret)?)),
            other => Err(format!("Unknown DNS provider: {}", other)),
        }
    }
}
