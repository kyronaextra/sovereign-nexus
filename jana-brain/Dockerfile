# Use Python 3.12-slim for maximum stability with gRPC wheels
FROM python:3.12-slim

# 1. Setup Environment
WORKDIR /app
ENV PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1 \
    NEXUS_PROTO_PY=/app/generated \
    PYTHONPATH=/app/src

# 2. Install System Dependencies
# We need build-essential and libpq-dev to compile gRPC and Postgres drivers
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    libpq-dev \
    && rm -rf /var/lib/apt/lists/*

# 3. Install Python Dependencies
# We install the heavy wheels first to leverage Docker layer caching
RUN pip install --no-cache-dir --upgrade pip && \
    pip install --no-cache-dir \
    "grpcio>=1.66" \
    "protobuf>=5.28" \
    "psycopg2-binary" \
    "fastapi" \
    "uvicorn[standard]" \
    "requests" \
    "python-dotenv" \
    "pydantic"

# 4. Copy Generated Protos
# This must be done before the source so the brain can import the types
COPY shared-proto/generated/python ./generated

# 5. Copy Source Code
COPY jana-brain/src ./src

# 6. Security: Run as non-root user
RUN useradd -m sovereign_user && chown -R sovereign_user:sovereign_user /app
USER sovereign_user

# 7. Execution
# We use uvicorn instead of raw python for production-grade API performance
# Adjusted to the correct JSON array format
ENTRYPOINT ["uvicorn", "main:app", "--host", "0.0.0.0", "--port", "8000", "--workers", "4"]