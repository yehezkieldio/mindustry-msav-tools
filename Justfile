fmt:
	cargo fmt --check

check:
	cargo check

clippy:
	cargo clippy --all-targets --all-features -- -D warnings
