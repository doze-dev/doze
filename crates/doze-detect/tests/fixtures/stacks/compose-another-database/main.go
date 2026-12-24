package main

import (
	"os"

	_ "github.com/jackc/pgx/v5/stdlib"
)

func main() { _ = os.Getenv("DATABASE_URL") }
