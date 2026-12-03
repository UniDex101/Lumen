# Lumen mod fingerprint (server-initiated)

Lumen never sends a fingerprint unsolicited. The server must ask.

## Request

Server sends a chat or plugin message containing the exact token:

```
LUMEN_FINGERPRINT_REQUEST:<nonce>
```

`<nonce>` is any printable string the server chooses (recommended: 16+ random bytes, base64).

## Response

The client replies in chat (or as a plugin response if the server uses one):

```
LUMEN_FINGERPRINT:<nonce>:<sha256>
```

`sha256` is the hex SHA-256 of:

```
sorted_lines = for each loaded mod, sorted by id:
    "<id>\t<version>\t<entrypoint_sha256>\n"
joined = concat(sorted_lines)
fingerprint = sha256(joined)
```

If no Lumen mods are loaded the fingerprint is the SHA-256 of the empty string.

## Example (pseudo)

```
mods = [
  ("lumen:zoom", "1.0.0", "a1b2..."),
  ("lumen:minimap", "0.2.1", "c3d4..."),
]
# sorted by id
text = "lumen:minimap\t0.2.1\tc3d4...\nlumen:zoom\t1.0.0\ta1b2...\n"
fingerprint = sha256(text)
```

## Notes for server owners

- The request must come from the server. Clients ignore the token if it appears only in local chat.
- A missing or malformed response can be treated as “no Lumen” or “refused”.
- The algorithm is public. Security comes from the server-chosen nonce and from including file hashes, not from secrecy.
- Sunrise itself does not currently send this; only Lumen clients that implement the handler will reply.

