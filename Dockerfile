# syntax=docker/dockerfile:1
#
# Minimal container for a verified static Linux build of yori-relay.
# Expects dist/<TARGETARCH>/yori-relay (amd64, arm64), prepared by
# .github/workflows/container.yml from a signed release's binaries.
FROM scratch

ARG TARGETARCH
COPY --chmod=0755 dist/${TARGETARCH}/yori-relay /yori-relay

USER 65532:65532
ENV YORI_HOME=/data
EXPOSE 443/udp 443/tcp

ENTRYPOINT ["/yori-relay"]
