# UNTESTED (no Docker on the build box). Build context: repo root.
FROM python:3.13-slim
WORKDIR /app
# Hashed lockfile: pip refuses any file whose sha256 is not listed (regenerate via requirements.in, see docs/OPERATIONS.md).
COPY jana-brain/requirements.txt ./requirements.txt
RUN pip install --no-cache-dir --require-hashes -r requirements.txt
COPY shared-proto/generated/python ./generated
COPY jana-brain/src ./src
ENV NEXUS_PROTO_PY=/app/generated
ENTRYPOINT ["python", "src/main.py"]
