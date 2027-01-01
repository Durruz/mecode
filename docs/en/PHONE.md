# Mecode on a phone

[Русский](../PHONE.md) · **English**

The phone opens the same window as the computer: chats, the canvas, modes, changes, settings and dictation. The agents work on the computer, so it must be on and Mecode must be open. You can connect at home and over mobile internet.

## How to connect

1. On the computer, open **Settings → Phone** and turn on **Open Mecode from a phone**.
2. If Mecode asks, press **Install cloudflared**. This free Cloudflare program connects the phone to the computer. Mecode downloads it from GitHub, about 50 MB, and verifies the checksum. You do not need a Cloudflare account.
3. When the address appears, press **Connect a phone** and point the camera at the QR code. The code works for 5 minutes and only once.
4. In the phone browser menu, choose **Add to Home Screen**. Mecode will open from its own icon, like an app, and will not ask for the code again.

The first time, Cloudflare does not publish the address right away; it usually takes a few minutes. Mecode waits and shows the QR code when the address works. The address stays the same after a restart. If Cloudflare does give a new one, connect the phone again.

On the chat canvas, one finger moves it and two fingers zoom. To read a chat full screen, press the button in the corner of its window.

## In Telegram

Mecode also opens right in Telegram, with a button in your own bot. No code is needed: Telegram confirms who opened the page.

1. Send `/newbot` to [@BotFather](https://t.me/BotFather), choose a name and copy the token.
2. In **Settings → Phone → Telegram**, paste the token and press **Connect**.
3. Point the camera at the QR code and press **Start** in the bot. The bot listens only to you and does not answer anyone else.
4. A **Mecode** button appears to the left of the message field. It opens the same window as on the computer.

When an agent finishes, asks a question or stops with an error, the bot writes to you. While you work in the Mecode window on the computer it stays silent, and starts a minute and a half after you last moved the mouse. The message holds the name of the chat and what happened; the conversation itself does not go to Telegram. If you do not see the messages, check that the chat with the bot is not muted.

On a phone the **Штаб** (Shtab) tile opens Shtab in place of the chat. Dot and Claude Duet open in the phone browser at their fixed site addresses; the separate window and signing in to accounts are not available there.

## What you cannot do from a phone

Open a terminal, install programs and plugins, see keys, sign in to a new account or connect another phone. These stay on the computer: a phone can be lost, and agents may have full access to files.

## Security

- Without a code, the address shows only the code field. After eight wrong attempts, sign-in closes for 5 minutes and issued codes stop working.
- **Disconnect** next to a phone in **Settings → Phone** closes access at once, even if the page is open. If you disconnect the “Telegram” sign-in, the bot stops letting you in until you connect it again.
- The bot token is kept with the other keys, not in the settings files. Do not show it to anyone.
- The connection is encrypted but goes through Cloudflare servers, so technically Cloudflare can read the conversation. If that does not suit you, leave phone access off.
- Turn off **Open Mecode from a phone**, and the address stops answering.

## Your own address and an email code

This adds one more check on top of the code from the computer: Cloudflare lets in only the person who receives a message at your email. You need your own domain in Cloudflare; the free plan is enough.

1. In the Cloudflare Zero Trust dashboard, create a tunnel and run the command it shows on the computer.
2. Point an address such as `mecode.example.com` to the tunnel, with `http://127.0.0.1:8460` as the service.
3. In Access, add an application with this address, allow only your email and choose the One-time PIN sign-in.
4. In Mecode, open **Settings → Phone → Your own address**, enter `https://mecode.example.com` and press **Save**.

To go back to the free address, clear the field and save.

## If it does not work

| What you see | What to do |
|---|---|
| “The address is almost ready” for more than a quarter of an hour | Turn access off and on again. If that does not help, try later: the delay is on Cloudflare's side |
| “No address yet” or “Connecting” for more than a minute | Your internet provider interferes with Cloudflare. This happens with some providers in Russia. Try again with a proxy turned on at the computer |
| The computer has an address, but the phone does not open the page | Switch the phone from Wi-Fi to mobile internet or back: often only one of the networks is blocked |
| “The code is wrong or has expired” | Press **Connect a phone** again and scan the new code |
| “Port 8460 is used by another program” | Close that program and turn access on again. The port matters only for your own address |
| The button in the bot opens an empty page | On the computer, check that Mecode is open and phone access is on |
| The bot is silent | Check that **Settings → Phone → Telegram** shows no error. Only one program can read a bot: create another one for a second computer |
| The phone asks for a code again | Access was revoked on the computer, or the browser cleared the site data. Connect the phone again |

**Settings → Computers** is for something else: access from the home network without Cloudflare, with a certificate on each device. [How it works](../RELEASE-0.8.1.md) (in Russian).
