<?php

declare(strict_types=1);

namespace Glint;

use Doctrine\DBAL\Driver\Connection as DriverConnection;
use Doctrine\DBAL\Driver\Middleware\AbstractConnectionMiddleware;
use Doctrine\DBAL\Driver\Middleware\AbstractDriverMiddleware;
use Doctrine\DBAL\Driver\Middleware\AbstractStatementMiddleware;
use Doctrine\DBAL\Driver\Result;
use Doctrine\DBAL\Driver\Statement;
use Doctrine\DBAL\ParameterType;
use Throwable;

// Doctrine DBAL driver wrappers that report each statement to Symfony::query(). Required by
// Symfony::doctrine() only when DBAL 3.2 or later is loaded. The method signatures fit DBAL 3 and
// 4 alike, except Statement::bindValue(), declared once per version below.

final class DoctrineDriver extends AbstractDriverMiddleware
{
    private string $glintConn;

    public function __construct(\Doctrine\DBAL\Driver $driver, string $conn)
    {
        parent::__construct($driver);
        $this->glintConn = $conn;
    }

    public function connect(array $params): DriverConnection
    {
        return new DoctrineConnection(parent::connect($params), $this->glintConn);
    }
}

final class DoctrineConnection extends AbstractConnectionMiddleware
{
    private string $glintConn;

    public function __construct(DriverConnection $connection, string $conn)
    {
        parent::__construct($connection);
        $this->glintConn = $conn;
    }

    public function prepare(string $sql): Statement
    {
        return new DoctrineStatement(parent::prepare($sql), $sql, $this->glintConn);
    }

    public function query(string $sql): Result
    {
        $t0 = microtime(true);
        try {
            $result = parent::query($sql);
        } catch (Throwable $e) {
            Symfony::query($sql, [], $this->glintConn, (microtime(true) - $t0) * 1000, null, $e);
            throw $e;
        }
        Symfony::query($sql, [], $this->glintConn, (microtime(true) - $t0) * 1000, null, null);
        return $result;
    }

    public function exec(string $sql): int
    {
        $t0 = microtime(true);
        try {
            $rows = (int) parent::exec($sql);
        } catch (Throwable $e) {
            Symfony::query($sql, [], $this->glintConn, (microtime(true) - $t0) * 1000, null, $e);
            throw $e;
        }
        Symfony::query($sql, [], $this->glintConn, (microtime(true) - $t0) * 1000, $rows, null);
        return $rows;
    }
}

trait DoctrineStatementRun
{
    private string $glintSql;
    private string $glintConn;
    /** @var array<int|string, mixed> */
    private array $glintParams = [];

    public function __construct(Statement $statement, string $sql, string $conn)
    {
        parent::__construct($statement);
        $this->glintSql = $sql;
        $this->glintConn = $conn;
    }

    /** DBAL 3 passes $params; DBAL 4 has none and ignores the extra argument. */
    public function execute($params = null): Result
    {
        $t0 = microtime(true);
        $bound = is_array($params) ? $params : $this->glintParams;
        try {
            $result = parent::execute($params);
        } catch (Throwable $e) {
            Symfony::query($this->glintSql, $bound, $this->glintConn, (microtime(true) - $t0) * 1000, null, $e);
            throw $e;
        }
        Symfony::query($this->glintSql, $bound, $this->glintConn, (microtime(true) - $t0) * 1000, null, null);
        return $result;
    }
}

if ((new \ReflectionMethod(AbstractStatementMiddleware::class, 'bindValue'))->hasReturnType()) {
    // DBAL 4
    final class DoctrineStatement extends AbstractStatementMiddleware
    {
        use DoctrineStatementRun;

        public function bindValue(int|string $param, mixed $value, ParameterType $type = ParameterType::STRING): void
        {
            $this->glintParams[$param] = $value;
            parent::bindValue($param, $value, $type);
        }
    }
} else {
    // DBAL 3
    final class DoctrineStatement extends AbstractStatementMiddleware
    {
        use DoctrineStatementRun;

        /** @param int|string $param */
        public function bindValue($param, $value, $type = ParameterType::STRING)
        {
            $this->glintParams[$param] = $value;
            return parent::bindValue($param, $value, $type);
        }
    }
}
