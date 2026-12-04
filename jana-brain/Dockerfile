# UNTESTED (no Docker on the build box). Build context: repo root.
# Base image pinned by tag and digest so a floating latest tag cannot slip in.
FROM python:3.13.18-slim-bookworm@sha256:f0fa218d5b06f9b9235024fa061cde2cb141f726de52134471053d2d9b5324a3
RUN groupadd --system --gid 10001 jana \
    && useradd --system --uid 10001 --gid jana --home-dir /app --shell /usr/sbin/nologin jana
WORKDIR /app
# Hashed lockfile: pip refuses any file whose sha256 is not listed (regenerate via requirements.in, see docs/OPERATIONS.md).
COPY jana-brain/requirements.txt ./requirements.txt
RUN pip install --no-cache-dir --require-hashes -r requirements.txt
COPY --chown=jana:jana shared-proto/generated/python ./generated
COPY --chown=jana:jana jana-brain/src ./src
ENV NEXUS_PROTO_PY=/app/generated
USER 10001:10001
ENTRYPOINT ["python", "src/main.py"]
