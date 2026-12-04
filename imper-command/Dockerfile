# UNTESTED (no Docker on the build box). Build context: repo root.
FROM golang:1-bookworm AS build
ENV GOTOOLCHAIN=auto CGO_ENABLED=0
WORKDIR /src
COPY shared-proto/generated/go ./shared-proto/generated/go
COPY imper-command ./imper-command
WORKDIR /src/imper-command
RUN go mod download && go build -o /out/imper ./cmd && go build -o /out/mockseller ./cmd/mockseller

FROM gcr.io/distroless/static-debian12
WORKDIR /app
COPY --from=build /out/imper /out/mockseller /usr/local/bin/
COPY imper-command/config ./config
EXPOSE 57051 8402
ENTRYPOINT ["/usr/local/bin/imper"]
