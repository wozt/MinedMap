# Private player IP history (0071)

The plugin records at most five distinct recent IP addresses per UUID, refreshing recency on reconnection and discarding the oldest on a sixth. Names are updated from Pumpkin, not the browser. The registry is stored privately in `plugins/data/minedmap-pumpkin/player-ips.json`. Do not serve or commit it; restrict host access and backups, and inform players of this collection and retention. Removing the file while the server is stopped resets the history. No IPs are printed to the plugin log. Online-mode servers only; the server's `is-online-mode` flag is the Java online-mode flag. Deploy only where player authentication and the Minecraft-side source address are reliable; IP-forwarded or offline-mode setups require separate review.

`GET /identity.json` returns only `{"recognized":true|false,"authenticated":false}`. A unique match is merely a hint, NOT proof of identity. Multiple UUIDs sharing an IP produce no match. There is no chat, command execution, operator permission or session in this patch. Even a unique IP may be shared or reassigned; subsequent chat authorization must require proof of control of the Minecraft account (e.g. a short-lived in-game pairing code). Never authorize operator messages by IP or preference cookie alone.

## Web IP source (disabled by default)

Set environment variables in the Pumpkin plugin override and restart. For direct connections ONLY, with no reverse proxy or shared transport peer:

```toml
[plugins.overrides.minedmap-pumpkin.environment]
MINEDMAP_WEB_IP_MODE = "direct"
```

For a reverse proxy, determine the **actual TCP peer IP as seen by the WASM** (not the plugin's own IP). Example below uses a fictional peer; replace it with the real address. Keep the WASM HTTP port private, accessible only to the intended reverse proxy. Do not select `direct` as a workaround for a proxy.

```toml
[plugins.overrides.minedmap-pumpkin.environment]
MINEDMAP_WEB_IP_MODE = "proxy"
MINEDMAP_TRUSTED_PROXY_IP = "172.20.0.1"
```

In the final trusted Nginx reverse proxy, overwrite the header on every request:

```nginx
proxy_set_header X-MinedMap-Client-IP $remote_addr;
```

If another proxy/CDN precedes Nginx, configure its verified real-IP handling first, restricting trust to its documented source ranges. Do not copy client-provided X-Forwarded-For or CF-Connecting-IP blindly. The plugin accepts exactly one literal client IP only from the configured peer. All other peers, duplicate headers, lists, invalid addresses and unknown or ambiguous matches fail closed. For `/identity.json`, preserve `Cache-Control: no-store`; bypass any shared cache/CDN rule. No cross-origin access should be enabled.

The 0071 API intentionally does not reveal the player's name or IP. The next phase must add authenticated pairing before allowing text submission. No terrain/cache migration, no fullrender.
