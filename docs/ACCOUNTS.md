# Connecting Google and Spotify

Gmail, Calendar Events and Spotify sign in with **OAuth 2.0**: authorization
code + PKCE, with a redirect to a listener on your own computer
(`http://127.0.0.1:43117/callback`, loopback interface only).

NovaBar ships **no API keys**. You register a free OAuth client with Google
and/or Spotify once, paste its client ID (and, for Google, client secret) into
**Customize → widget settings**, then press **Connect**. Your browser opens
the provider's own consent page. NovaBar never sees your password.

What is stored: only the long-lived *refresh token* plus your client ID and
secret, in Windows Credential Manager (`NovaBar:google_gmail_oauth`,
`NovaBar:google_calendar_oauth`, `NovaBar:spotify_oauth`). Access tokens are
kept in memory only. **Disconnect** deletes the entry. For Google it also
revokes the token at Google. For Spotify, remove the app at
<https://www.spotify.com/account/apps/>.

| Widget | Scope requested | What it allows |
| --- | --- | --- |
| Gmail | `gmail.metadata` | Labels and message headers (sender, subject). **Not** message bodies or attachments. Read-only. |
| Calendar Events | `calendar.events.readonly` | Read your events. Read-only. |
| Spotify | `user-read-playback-state`, `user-modify-playback-state` | See what is playing; play/pause/skip (Premium). |

Gmail and Calendar are separate connections, so each widget only gets the
access it needs.

## Google (Gmail, Calendar Events)

1. Open <https://console.cloud.google.com/>, then create (or pick) a project.
2. **APIs & Services → Library**: enable **Gmail API** and/or
   **Google Calendar API**.
3. **Google Auth Platform → Branding / Audience** (the OAuth consent screen):
   User type *External*, fill in the app name and your email. Under
   **Audience → Test users**, add your own Google account.
4. **Data access**: add the scope(s) above.
5. **Clients → Create client → Application type: Desktop app**. Copy the
   **Client ID** and **Client secret**.
6. In NovaBar: **Customize → Gmail (or Calendar Events) → ⚙**, save the
   client ID and secret, then press **Connect**.

> While the Google project's publishing status is *Testing*, Google expires
> refresh tokens after 7 days. The card then shows "Sign-in expired". Press
> Connect again, or publish the app (for `gmail.metadata`, a restricted
> scope, Google requires verification for apps used by others).

## Spotify

1. Open <https://developer.spotify.com/dashboard> and **Create app**.
2. Redirect URI: `http://127.0.0.1:43117/callback` (exactly). API: *Web API*.
3. In **User Management**, add the Spotify account you will use (apps in
   development mode only work for listed users).
4. Copy the **Client ID**. Spotify's PKCE flow needs no client secret.
5. In NovaBar: **Customize → Spotify → ⚙**, save the client ID, press
   **Connect**.

Playback control (play/pause/skip) needs Spotify Premium. Without it the
widget shows what is playing and says that control is unavailable.

## Troubleshooting

* **"port 43117 is in use"**: another sign-in is still waiting, or another
  program uses the port. Close it, or wait 5 minutes for the pending
  sign-in to time out.
* **"the client ID or secret was rejected"**: re-copy them. The OAuth client
  must be of type *Desktop app* (Google).
* **Spotify `INVALID_CLIENT: Invalid redirect URI`**: the redirect URI in the
  dashboard must be exactly `http://127.0.0.1:43117/callback`.
