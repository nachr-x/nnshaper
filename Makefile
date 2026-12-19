.PHONY: all daemon app icon bundle dmg test install-daemon uninstall-daemon clean

all: bundle

daemon:
	cd daemon && cargo build --release

app:
	cd app && swift build -c release

icon:
	bash scripts/make-icns.sh

bundle: daemon app
	bash scripts/bundle-app.sh

dmg: bundle
	bash scripts/package-dmg.sh

test:
	cd daemon && cargo test

install-daemon: daemon
	sudo bash scripts/install-daemon.sh

uninstall-daemon:
	sudo bash scripts/uninstall-daemon.sh

clean:
	cd daemon && cargo clean
	cd app && swift package clean
	rm -rf build
