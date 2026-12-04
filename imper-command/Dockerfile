# UNTESTED (no Docker on the build box). Build context: repo root.
# Base images are pinned by tag and digest so a floating latest tag cannot slip in.
FROM golang:1.27.4-bookworm@sha256:ce59b41415e2524ae99926fe1f37ce48ba8c194dcbd2a56a65436cdcefa2bd34 AS build
ENV GOTOOLCHAIN=local CGO_ENABLED=0
WORKDIR /src
COPY shared-proto/generated/go ./shared-proto/generated/go
COPY imper-command ./imper-command
WORKDIR /src/imper-command
RUN go mod download && go build -o /out/imper ./cmd && go build -o /out/mockseller ./cmd/mockseller

# :nonroot is uid/gid 65532; the image has no shell and no package manager.
FROM gcr.io/distroless/static-debian12:nonroot@sha256:afa5c872c891853ca7fcf1f12c3edb23f7eeef36189728842dd51042ff57f7ab
WORKDIR /app
COPY --from=build --chown=nonroot:nonroot /out/imper /out/mockseller /usr/local/bin/
COPY --chown=nonroot:nonroot imper-command/config ./config
# Numeric uid:gid (distroless nonroot) so the runtime can verify non-root without /etc/passwd lookups.
USER 65532:65532
EXPOSE 57051 8402
ENTRYPOINT ["/usr/local/bin/imper"]
