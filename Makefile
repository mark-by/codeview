# release публикует обновление и GitHub Release с DMG и тегом v<версия>.
# Нужны авторизация gh и чистая ветка, отправленная в origin. Описание: NOTES.
# release-local только собирает и подписывает.
# Для подписи сертификатом задайте APPLE_SIGNING_IDENTITY.
# Чтобы отправить DMG в Apple, задайте также APPLE_NOTARY_PROFILE.
# Укажите имя профиля notarytool из связки ключей.
.PHONY: release release-local
.DEFAULT_GOAL := release-local
release:
	/bin/bash packaging/macos/release.sh --publish

release-local:
	/bin/bash packaging/macos/release.sh --local
