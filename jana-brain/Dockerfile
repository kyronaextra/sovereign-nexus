# UNTESTED (no Docker on the build box). Build context: repo root.
FROM python:3.13-slim
WORKDIR /app
RUN pip install --no-cache-dir "grpcio>=1.66" "protobuf>=5.28"
COPY shared-proto/generated/python ./generated
COPY jana-brain/src ./src
ENV NEXUS_PROTO_PY=/app/generated
ENTRYPOINT ["python", "src/main.py"]
