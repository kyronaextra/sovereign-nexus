"""Thin python-telegram-bot adapter. Long polling only: no webhook, no public hosting for the bot."""
from __future__ import annotations

import io
import logging

from telegram import (BotCommand, InlineKeyboardButton, InlineKeyboardMarkup, KeyboardButton, ReplyKeyboardMarkup, Update, WebAppInfo)
from telegram.ext import Application, CallbackQueryHandler, ContextTypes, MessageHandler, filters

from .core import BotCore, Reply

log = logging.getLogger("jana.bot")
COMMANDS = [("balance", "x402JANA + ETH of the JANA wallet"), ("receive", "make an x402 payment request"),
            ("payments", "recent payments + Lumina traces"), ("send", "send x402JANA (needs Confirm)"),
            ("status", "gateway / JANUS / settlement state"),
            ("price", "live quotes (read-only, no trading)"),
            ("app", "open the JANA Mini App"), ("help", "list commands")]


def _markup(r: Reply):
    """Inline Confirm/Cancel buttons, or a reply-keyboard button that opens the static Mini App.
    (sendData only works for Mini Apps opened from a keyboard button, so no menu button / inline web_app.)"""
    if r.buttons:
        return InlineKeyboardMarkup([[InlineKeyboardButton(label, callback_data=data) for label, data in r.buttons]])
    if r.web_app_url:
        return ReplyKeyboardMarkup([[KeyboardButton("Open JANA", web_app=WebAppInfo(url=r.web_app_url))]], resize_keyboard=True, is_persistent=True)
    return None


async def _send(message, r: Reply) -> None:
    pics = list(r.photos) if getattr(r, "photos", None) else []
    if not pics and r.photo:
        pics = [(r.photo, "Scan with a wallet (Arbitrum Sepolia, x402JANA)")]
    for i, (png, cap) in enumerate(pics):
        await message.reply_photo(io.BytesIO(png), caption=cap, reply_markup=_markup(r) if i == len(pics) - 1 and not r.text else None)
    if r.text:
        await message.reply_text(r.text, reply_markup=_markup(r), disable_web_page_preview=True)


def build_application(token: str, core: BotCore) -> Application:
    def is_private(update: Update) -> bool:
        return bool(update.effective_chat and update.effective_chat.type == "private")

    async def on_message(update: Update, ctx: ContextTypes.DEFAULT_TYPE):
        m, u = update.effective_message, update.effective_user
        if not m or not m.text:
            return
        uname = u.username if u else None
        r = await core.handle_text(u.id if u else None, m.text, is_private(update), uname)
        if r:
            await _send(m, r)

    async def on_web_app_data(update: Update, ctx: ContextTypes.DEFAULT_TYPE):
        m, u = update.effective_message, update.effective_user
        if not m or not m.web_app_data:
            return
        r = await core.handle_webapp_data(u.id if u else None, m.web_app_data.data, is_private(update), u.username if u else None)
        await _send(m, r)

    async def on_callback(update: Update, ctx: ContextTypes.DEFAULT_TYPE):
        q = update.callback_query
        if not q:
            return
        fu = q.from_user
        r = await core.handle_callback(fu.id if fu else None, q.data or "", is_private(update), fu.username if fu else None)
        await q.answer()
        try:
            await q.edit_message_reply_markup(reply_markup=None)   # buttons are single-use
        except Exception:
            pass
        if q.message:
            await _send(q.message, r)

    async def post_init(app: Application):
        try:
            await app.bot.set_my_commands([BotCommand(c, d) for c, d in COMMANDS])
        except Exception as e:
            log.warning("set_my_commands failed: %s", e.__class__.__name__)

    app = Application.builder().token(token).post_init(post_init).build()
    app.add_handler(MessageHandler(filters.COMMAND, on_message))
    app.add_handler(MessageHandler(filters.StatusUpdate.WEB_APP_DATA, on_web_app_data))
    app.add_handler(CallbackQueryHandler(on_callback))

    async def on_error(update, ctx):
        log.warning("handler error: %s", ctx.error.__class__.__name__)  # class only: the message can carry the token URL
    app.add_error_handler(on_error)
    return app
