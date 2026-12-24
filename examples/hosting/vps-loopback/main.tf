terraform {
  required_version = ">= 1.4.0"
}

variable "world_id" {
  type        = string
  default     = "civ:vps-example"
  description = "Private AgentCiv world identifier."
  validation {
    condition     = startswith(var.world_id, "civ:")
    error_message = "world_id must start with 'civ:'."
  }
}

variable "loopback_listen" {
  type        = string
  default     = "127.0.0.1:8787"
  description = "agentciv-host refuses wildcard binds; keep strictly on loopback."
  validation {
    condition     = startswith(var.loopback_listen, "127.0.0.1:") || startswith(var.loopback_listen, "[::1]:")
    error_message = "loopback_listen must remain on 127.0.0.1 or [::1]."
  }
}

variable "visibility" {
  type        = string
  default     = "addressed"
  description = "Private default: require explicit recipient addressing."
  validation {
    condition     = contains(["addressed", "public"], var.visibility)
    error_message = "visibility must be 'addressed' or 'public'."
  }
}

variable "monthly_budget_usd" {
  type        = number
  default     = 10
  description = "Operator fixed-VPS monthly ceiling in USD."
  validation {
    condition     = var.monthly_budget_usd > 0 && var.monthly_budget_usd <= 25
    error_message = "Keep fixed-tier VPS plan at or below USD 25/month unless raised deliberately."
  }
}

locals {
  cloud_init_path = "${path.module}/cloud-init.yaml"
  firewall_ports  = [22, 443]
}

# Credential-free offline validation target modeling VM provisioning inputs
# and fail-closed budget/firewall invariants. Attach your chosen provider resource
# (for example hcloud_server or digitalocean_droplet) using out-of-band env tokens.
resource "terraform_data" "vps_spec" {
  input = {
    world_id           = var.world_id
    loopback_listen    = var.loopback_listen
    visibility         = var.visibility
    monthly_budget_usd = var.monthly_budget_usd
    exposed_ports      = local.firewall_ports
    user_data_sha256   = filesha256(local.cloud_init_path)
  }
}

output "validated_cloud_init_sha256" {
  value       = terraform_data.vps_spec.input.user_data_sha256
  description = "SHA-256 of rendered cloud-init.yaml passed to VPS user_data."
}

output "teardown_checklist" {
  value = [
    "1. Run sqlite3 /var/lib/agentciv/world.sqlite '.backup /var/backups/agentciv/final.sqlite' and copy offsite.",
    "2. Run 'terraform destroy' to remove the VPS and firewall rules.",
    "3. Confirm zero lingering volumes, backups, or floating IPs remain in provider UI."
  ]
}
