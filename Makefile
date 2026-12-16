# По умолчанию make release подписывает только приложение (ad hoc).
# Для подписи сертификатом задайте APPLE_SIGNING_IDENTITY.
# Чтобы отправить DMG в Apple, задайте также APPLE_NOTARY_PROFILE.
# Укажите имя профиля notarytool из связки ключей.
.PHONY: release
release:
	/bin/bash packaging/macos/release.sh
